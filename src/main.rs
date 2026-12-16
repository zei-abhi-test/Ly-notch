#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod platform;
mod ui;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::core::Result;

use crate::core::config::{diff_modules, ModuleKind, NotchConfig};
use crate::core::events::{
    CardKind, PlatformCommand, PlatformEvent, PlaybackState, UiAction,
};
use crate::core::state::{
    NotchCore, StateEffects, TransientAlert, UiSnapshot, CANVAS_HEIGHT, CANVAS_WIDTH, TOP_PADDING,
};
use crate::platform::audio_devices::{set_default_audio_endpoint, AudioDeviceMonitor};
use crate::platform::audio_loopback::AudioLoopbackMonitor;
use crate::platform::audio_mixer::{open_windows_app_volume_mixer, AudioMixerManager};
use crate::platform::clipboard::{
    capture_clipboard_on_update, copy_shelf_item_to_clipboard, open_shelf_file, ClipboardListener,
};
use crate::platform::config_watcher::{
    default_config_path, default_todos_path, ensure_and_load_config, load_todos_from_disk,
    save_config_to_disk, save_todos_to_disk, ConfigWatcher,
};
use crate::platform::display::{
    compute_notch_window_rect, dpi_for_window, enable_per_monitor_dpi_v2, select_target_monitor,
};
use crate::platform::drop_shelf::{
    is_primary_mouse_button_down, start_drag_out, DropShelfTarget,
};
use crate::platform::fullscreen::FullscreenWatcher;
use crate::platform::input::set_keyboard_raw_input;
use crate::platform::ipc::IpcServer;
use crate::platform::launcher::launch_browser_link;
use crate::platform::link_dialog::open_add_link_dialog;
use crate::platform::media_smtc::SmtcMonitor;
use crate::platform::notifications::{
    activate_notification_app, open_windows_notification_settings, NotificationAccessState,
    NotificationMonitor,
};
use crate::platform::os_caps::OsCaps;
use crate::platform::privacy::PrivacyMonitor;
use crate::platform::scripts::ScriptRunner;
use crate::platform::sysmon::SysMonCollector;
use crate::platform::system_osd::SystemOsdMonitor;
use crate::platform::time::{local_calendar_date, local_epoch_secs};
use crate::platform::todo_dialog::open_add_todo_dialog;
use crate::platform::volume_osd::VolumeOsdMonitor;
use crate::platform::weather::spawn_weather_fetch;
use crate::platform::window::{run_event_loop, NotchAppHandler, NotchWindow};
use crate::ui::geometry::{
    bubble_rect_from_snapshot, hit_test_island, pill_rect_from_snapshot, IslandHit, PillRect,
};
use crate::ui::hit_test::{ControlId, CursorKind, HitRegistry, ScrollTarget};
use crate::ui::renderer::Renderer;
use crate::ui::spring::{NotchSprings, SpringParams};
use crate::ui::widgets::media::AudioVisualizer;
use crate::ui::widgets::sysmon::SysMonAnimator;

struct OleGuard;

impl OleGuard {
    fn init() -> Result<Self> {
        unsafe {
            OleInitialize(None)?;
        }
        Ok(Self)
    }
}

impl Drop for OleGuard {
    fn drop(&mut self) {
        unsafe {
            OleUninitialize();
        }
    }
}

struct ModuleHandles {
    smtc: Option<SmtcMonitor>,
    loopback: Option<AudioLoopbackMonitor>,
    volume_osd: Option<VolumeOsdMonitor>,
    audio_devices: Option<AudioDeviceMonitor>,
    audio_mixer: Option<AudioMixerManager>,
    system_osd: Option<SystemOsdMonitor>,
    privacy: Option<PrivacyMonitor>,
    ipc: Option<IpcServer>,
    scripts: Option<ScriptRunner>,
    drop_shelf: Option<DropShelfTarget>,
    clipboard: Option<ClipboardListener>,
    notifications: Option<NotificationMonitor>,
    notif_access: NotificationAccessState,
}

impl ModuleHandles {
    fn init_enabled(
        cfg: &NotchConfig,
        hwnd: HWND,
        tx: &Sender<PlatformEvent>,
        is_windows_11: bool,
    ) -> Self {
        if cfg.modules.system_osd {
            let _ = set_keyboard_raw_input(hwnd, true);
        }
        let scripts = (!cfg.script_modules.is_empty())
            .then(|| ScriptRunner::start(&cfg.script_modules, hwnd, tx))
            .filter(|r| !r.is_empty());
        let (notifications, notif_access) = if cfg.modules.notifications {
            NotificationMonitor::start(hwnd, tx.clone())
        } else {
            (None, NotificationAccessState::NotEnabled)
        };

        Self {
            smtc: cfg.modules.media.then(|| SmtcMonitor::start(hwnd, tx.clone())),
            loopback: None,
            volume_osd: cfg
                .modules
                .system_osd
                .then(|| VolumeOsdMonitor::start(hwnd, tx.clone()).ok())
                .flatten(),
            audio_devices: cfg
                .modules
                .system_osd
                .then(|| AudioDeviceMonitor::start(hwnd, tx.clone()).ok())
                .flatten(),
            audio_mixer: cfg
                .modules
                .system_osd
                .then(|| AudioMixerManager::start(hwnd, tx.clone(), is_windows_11).ok())
                .flatten(),
            system_osd: cfg
                .modules
                .system_osd
                .then(|| SystemOsdMonitor::start(hwnd, tx.clone()).ok())
                .flatten(),
            privacy: cfg
                .modules
                .privacy_dots
                .then(|| PrivacyMonitor::start(hwnd, tx.clone()).ok())
                .flatten(),
            ipc: cfg
                .modules
                .ipc
                .then(|| IpcServer::start(hwnd, tx.clone()).ok())
                .flatten(),
            scripts,
            drop_shelf: cfg
                .modules
                .file_shelf
                .then(|| DropShelfTarget::register(hwnd, tx.clone()).ok())
                .flatten(),
            clipboard: cfg
                .modules
                .file_shelf
                .then(|| ClipboardListener::start(hwnd).ok())
                .flatten(),
            notifications,
            notif_access,
        }
    }

    fn sync_loopback(
        &mut self,
        cfg: &NotchConfig,
        playback: PlaybackState,
        hwnd: HWND,
        tx: &Sender<PlatformEvent>,
    ) {
        let should_run =
            cfg.modules.media && cfg.modules.visualizer && playback == PlaybackState::Playing;

        if should_run && self.loopback.is_none() {
            self.loopback = AudioLoopbackMonitor::start(hwnd, tx.clone()).ok();
        } else if !should_run && self.loopback.is_some() {
            self.loopback = None;
        }
    }
}

struct AppState<'a> {
    core: NotchCore,
    springs: NotchSprings,
    spring_params: SpringParams,
    visualizer: AudioVisualizer,
    sysmon: SysMonCollector,
    sysmon_anim: SysMonAnimator,
    hits: HitRegistry,
    renderer: Renderer,
    window: &'a NotchWindow,
    fullscreen_watcher: &'a FullscreenWatcher,
    modules: ModuleHandles,
    os_caps: OsCaps,
    config_path: PathBuf,
    todos_path: PathBuf,
    start_instant: Instant,
    sysmon_sampling: bool,
    hwnd_hidden: bool,
    seek_bar_hover_t: f32,
    alert_total_ms: u32,
    alert_remaining_ms: u32,
    alert_started_at: Option<Instant>,
    bg_tx: Sender<PlatformEvent>,
    bg_rx: Receiver<PlatformEvent>,
}

impl<'a> AppState<'a> {
    fn now_ms(&self) -> u64 {
        self.start_instant.elapsed().as_millis() as u64
    }

    fn to_logical(&self, x: f32, y: f32) -> (f32, f32) {
        let dpi = self.core.dpi.max(48.0);
        (x * 96.0 / dpi, y * 96.0 / dpi)
    }

    fn sync_alert_timer_if_visible(&mut self, dur: Option<u32>) {
        match dur {
            Some(ms) if self.core.is_visible() => {
                self.alert_total_ms = ms;
                self.alert_remaining_ms = ms;
                self.alert_started_at = Some(Instant::now());
                self.window.sync_alert_timer(Some(ms));
            }
            _ => {
                self.alert_total_ms = 0;
                self.alert_remaining_ms = 0;
                self.alert_started_at = None;
                self.window.sync_alert_timer(None);
            }
        }
    }

    fn pause_alert_countdown(&mut self) {
        if let Some(started) = self.alert_started_at.take() {
            let elapsed = started.elapsed().as_millis() as u32;
            self.alert_remaining_ms = self.alert_remaining_ms.saturating_sub(elapsed).max(300);
            self.window.sync_alert_timer(None);
        }
    }

    fn resume_alert_countdown(&mut self) {
        if self.core.is_visible()
            && self.core.is_interactive_alert_active()
            && self.alert_started_at.is_none()
            && self.alert_remaining_ms > 0
        {
            self.alert_started_at = Some(Instant::now());
            self.window
                .sync_alert_timer(Some(self.alert_remaining_ms.max(250)));
        }
    }

    fn alert_progress_ratio(&self) -> Option<f32> {
        if !self.core.is_interactive_alert_active() || self.alert_total_ms == 0 {
            return None;
        }
        let rem = match self.alert_started_at {
            Some(started) => self
                .alert_remaining_ms
                .saturating_sub(started.elapsed().as_millis() as u32),
            None => self.alert_remaining_ms,
        };
        Some((rem as f32 / self.alert_total_ms as f32).clamp(0.0, 1.0))
    }

    fn sync_media_runtime(&mut self) {
        if !self.core.is_visible() {
            self.window.sync_media_timer(false);
            self.modules.loopback = None;
            self.visualizer.set_stopped();
            return;
        }
        self.modules.sync_loopback(
            &self.core.config,
            self.core.media.playback,
            self.window.hwnd,
            &self.bg_tx,
        );
        self.window.sync_media_timer(
            self.core.config.modules.media
                && self.core.media.playback == PlaybackState::Playing
                && self.core.media.duration_ms > 0,
        );
        if self.core.media.playback != PlaybackState::Playing {
            self.visualizer.set_stopped();
        }
    }

    fn reschedule_activity_timer(&self) {
        if !self.core.is_visible() {
            self.window.stop_activity_timer();
            return;
        }
        match self.core.activities.next_expiry_ms(self.now_ms()) {
            Some(ms) => self.window.start_activity_timer(ms.min(u32::MAX as u64) as u32),
            None => self.window.stop_activity_timer(),
        }
    }

    fn sync_sysmon(&mut self) {
        let should_run = self.core.is_visible()
            && (self.core.config.modules.system_monitor
                || self.core.todos.has_pending_due_checks());
        if should_run && !self.sysmon_sampling {
            self.sysmon_sampling = true;
            if self.core.config.modules.system_monitor {
                let sample = self.sysmon.sample();
                self.core.apply_sysmon_sample(sample, Instant::now());
            }
            self.window.sync_sysmon_timer(true);
        } else if !should_run && self.sysmon_sampling {
            self.sysmon_sampling = false;
            self.window.sync_sysmon_timer(false);
        }
    }

    fn sync_window_rgn(&self, snapshot: &UiSnapshot, allow_drop_halo: bool) {
        if self.springs.any_active()
            || allow_drop_halo
            || self.core.hovered
            || self.core.shelf.drag_hovering
        {
            self.window.sync_hit_region(None);
            return;
        }
        let scale = self.core.dpi_scale.max(1.0);
        let pill = pill_rect_from_snapshot(snapshot, CANVAS_WIDTH, TOP_PADDING);
        let bubble = bubble_rect_from_snapshot(snapshot, CANVAS_WIDTH, TOP_PADDING);
        let to_phys = |r: PillRect| {
            (
                (r.x * scale).floor() as i32 - 6,
                (r.y * scale).floor() as i32 - 6,
                ((r.x + r.width) * scale).ceil() as i32 + 6,
                ((r.y + r.height) * scale).ceil() as i32 + 6,
                ((r.radius * scale).round() * 2.0 + 12.0).max(2.0) as i32,
            )
        };
        self.window
            .sync_hit_region(Some((to_phys(pill), bubble.map(to_phys))));
    }

    fn suspend_idle_work(&mut self) {
        self.window.set_visible(false);
        self.hwnd_hidden = true;
        self.window.set_click_through(true);
        self.window.stop_all_timers();
        self.alert_started_at = None;
        self.modules.loopback = None;
        self.visualizer.set_stopped();
        self.hits.cancel_interaction();
        self.sysmon_sampling = false;
    }

    fn spawn_weather_refresh(&self) {
        let d = &self.core.config.dashboard;
        spawn_weather_fetch(
            self.window.hwnd,
            self.bg_tx.clone(),
            d.city.clone(),
            d.latitude,
            d.longitude,
            d.temperature_unit.clone(),
        );
    }

    fn resume_from_hide(&mut self) {
        self.hwnd_hidden = false;
        self.window.set_visible(true);
        self.core.apply_local_date(local_calendar_date());
        self.sync_sysmon();
        self.window
            .sync_focus_timer(self.core.timer.recommended_tick_ms());
        self.sync_media_runtime();
        if let Some(ref alert) = self.core.popups.active {
            let dur = self.core.popups.duration_for(alert);
            self.sync_alert_timer_if_visible(Some(dur));
        }
        self.window.sync_weather_timer(true);
        self.reschedule_activity_timer();
    }

    fn make_snapshot(&self) -> UiSnapshot {
        let base = self.springs.snapshot(self.core.hovered);
        let (title, artist, has_track) = match &self.core.media.track {
            Some(t) => (t.title.clone(), t.artist.clone(), true),
            None => (String::new(), String::new(), false),
        };
        let (primary_compact, _) = self.core.resolve_compact_slots();
        let now = Instant::now();
        let (media_elapsed_text, media_duration_text) = self.core.media.formatted_times_live(now);
        UiSnapshot {
            width: base.width,
            height: base.height,
            corner_radius: base.corner_radius,
            content_opacity: base.content_opacity,
            offset_x: base.offset_x,
            offset_y: base.offset_y,
            bubble_width: base.bubble_width,
            bubble_offset_x: base.bubble_offset_x,
            bubble_opacity: base.bubble_opacity,
            hovered: base.hovered,
            active_card: self.core.resolved_card(),
            primary_compact,
            secondary_bubble: self.core.secondary_bubble_snapshot(),
            available_cards: self.core.available_cards(),
            title,
            artist,
            playback: self.core.media.playback,
            has_track,
            art_revision: self.core.media.art_revision,
            media_position_ratio: self.core.media.live_position_ratio(now),
            media_source_app: self.core.media.source_app.clone(),
            media_session_count: self.core.media.session_count,
            media_session_index: self.core.media.active_session_index,
            media_elapsed_text,
            media_duration_text,
            bars: self.visualizer.bars,
            active_alert: self.core.popups.active.clone(),
            alert_pending_count: self.core.popups.pending_count(),
            alert_progress: self.alert_progress_ratio(),
            battery: self.core.battery,
            privacy: self.core.privacy.clone(),
            volume_level: self.core.volume_level,
            volume_muted: self.core.volume_muted,
            audio_devices: self.core.audio_devices.clone(),
            audio_sessions: self.core.audio_sessions.clone(),
            audio_mixer_scroll: self.core.audio_mixer_scroll,
            activity: self.core.active_activity_snapshot(),
            script_pill: self.core.active_script_pill(),
            timer: self.core.timer_snapshot(),
            todos: self.core.todos.items.clone(),
            todo_open_count: self.core.todos.open_count(),
            todo_scroll: self.core.todo_scroll,
            now_epoch_secs: self.core.now_epoch_secs,
            shelf: self.core.shelf_snapshot(),
            sysmon: self.core.sysmon.snapshot(Instant::now()),
            sysmon_disk_ceil: self.sysmon_anim.disk_display_max,
            sysmon_net_ceil: self.sysmon_anim.net_display_max,
            links: self.core.config.links.clone(),
            calendar_today: self.core.calendar_today,
            calendar_view: self.core.calendar_view,
            weather: self.core.weather.clone(),
            dashboard_status_mode: self.core.dashboard_status_mode,
            seek_bar_hover_t: self.seek_bar_hover_t,
        }
    }

    fn render_if_visible(&mut self) {
        if self.core.is_visible() {
            let snapshot = self.make_snapshot();
            self.sync_window_rgn(&snapshot, false);
            let _ = self
                .renderer
                .render(&snapshot, &self.core.theme, &mut self.hits);
        }
    }

    fn execute_commands(&mut self, commands: Vec<PlatformCommand>) {
        let mut needs_render = false;
        for cmd in commands {
            match cmd {
                PlatformCommand::SmtcControl(action) => {
                    if let Some(ref smtc) = self.modules.smtc {
                        smtc.send_control(action);
                    }
                }
                PlatformCommand::SmtcSeekRatio(ratio) => {
                    if let Some(ref smtc) = self.modules.smtc {
                        smtc.send_seek_ratio(ratio);
                    }
                }
                PlatformCommand::SmtcCycleSession => {
                    if let Some(ref smtc) = self.modules.smtc {
                        smtc.cycle_session();
                    }
                }
                PlatformCommand::SyncFocusTimer(interval) => {
                    self.window.sync_focus_timer(interval);
                    self.springs.set_targets(self.core.target());
                }
                PlatformCommand::ScheduleAlertTimer(duration) => {
                    self.sync_alert_timer_if_visible(duration);
                    self.springs.set_targets(self.core.target());
                }
                PlatformCommand::PlayTimerChime => {
                    self.window.play_chime();
                    self.springs.set_targets(self.core.target());
                }
                PlatformCommand::StartShelfDragOut(paths) => {
                    let _ = start_drag_out(&paths);
                }
                PlatformCommand::CopyShelfItem(item) => {
                    let _ = copy_shelf_item_to_clipboard(&item);
                }
                PlatformCommand::OpenShelfFile(path) => {
                    open_shelf_file(&path);
                }
                PlatformCommand::ScheduleShelfFlashTimer(ms) => {
                    self.window.start_shelf_flash_timer(ms);
                }
                PlatformCommand::AdjustVolumeSteps(delta) => {
                    if let Some(ref vo) = self.modules.volume_osd {
                        vo.adjust_volume_steps(delta);
                    }
                }
                PlatformCommand::SetVolumeLevel(level) => {
                    if let Some(ref vo) = self.modules.volume_osd {
                        vo.set_volume_scalar(level);
                    }
                }
                PlatformCommand::ToggleRenderMute => {
                    if let Some(ref vo) = self.modules.volume_osd {
                        vo.toggle_render_mute();
                    }
                }
                PlatformCommand::SetDefaultAudioDevice(id) => {
                    if set_default_audio_endpoint(&id) {
                        if let Some(ref mut vo) = self.modules.volume_osd {
                            vo.rebind_default_render();
                        }
                    }
                }
                PlatformCommand::ToggleMicMute => {
                    if let Some(ref vo) = self.modules.volume_osd {
                        vo.toggle_mic_mute();
                    }
                }
                PlatformCommand::LaunchLink(link) => {
                    let _ = launch_browser_link(&link);
                }
                PlatformCommand::SaveConfigLinks => {
                    save_config_to_disk(&self.config_path, &self.core.config);
                }
                PlatformCommand::OpenAddTodoDialog => {
                    open_add_todo_dialog(
                        self.window.hwnd,
                        self.bg_tx.clone(),
                        self.is_capture_excluded(),
                    );
                }
                PlatformCommand::SaveTodosDisk => {
                    save_todos_to_disk(&self.todos_path, &self.core.todos);
                    self.sync_sysmon();
                }
                PlatformCommand::SetAppVolume { pids, level } => {
                    if let Some(ref mixer) = self.modules.audio_mixer {
                        mixer.set_app_volume(pids, level);
                    }
                }
                PlatformCommand::ToggleAppMute(pids) => {
                    if let Some(ref mixer) = self.modules.audio_mixer {
                        mixer.toggle_app_mute(pids);
                    }
                }
                PlatformCommand::SetAppAudioRoute { pids, device_id } => {
                    if let Some(ref mixer) = self.modules.audio_mixer {
                        mixer.set_app_route(pids, device_id);
                    }
                }
                PlatformCommand::RefreshAudioSessions => {
                    if let Some(ref mixer) = self.modules.audio_mixer {
                        mixer.request_refresh();
                    }
                }
                PlatformCommand::OpenWindowsAudioMixer => {
                    open_windows_app_volume_mixer();
                }
                PlatformCommand::RefreshWeather => {
                    self.spawn_weather_refresh();
                }
                PlatformCommand::OpenAddLinkDialog => {
                    open_add_link_dialog(
                        self.window.hwnd,
                        self.bg_tx.clone(),
                        self.is_capture_excluded(),
                    );
                }
                PlatformCommand::DismissNotification(id) => {
                    if let Some(ref notif) = self.modules.notifications {
                        notif.remove_notification(id);
                    }
                    self.springs.set_targets(self.core.target());
                }
                PlatformCommand::ActivateNotification { id, aumid, .. } => {
                    activate_notification_app(&aumid);
                    if let Some(ref notif) = self.modules.notifications {
                        notif.remove_notification(id);
                    }
                    self.springs.set_targets(self.core.target());
                }
                PlatformCommand::RenderNow => {
                    needs_render = true;
                }
            }
        }
        if needs_render {
            self.springs.set_targets(self.core.target());
            self.render_if_visible();
        }
    }

    fn dispatch_action(&mut self, action: UiAction) {
        let cmds = self.core.handle_action(action, Instant::now());
        self.sync_sysmon();
        self.execute_commands(cmds);
    }

    fn apply_state_effects(&mut self, effects: StateEffects) {
        if effects.visibility_changed {
            if !effects.visible {
                self.suspend_idle_work();
            } else {
                self.resume_from_hide();
            }
        }
        self.sync_sysmon();

        if effects.targets_changed {
            self.springs.set_targets(self.core.target());
        }

        if effects.visible && (effects.visibility_changed || effects.targets_changed) {
            self.render_if_visible();
        }
    }

    fn sync_monitor_layout(&mut self) {
        let Some(monitor) = select_target_monitor(&self.core.config.general.monitor) else {
            return;
        };
        let (x, y, phys_w, phys_h, scale) = compute_notch_window_rect(
            &monitor,
            CANVAS_WIDTH,
            CANVAS_HEIGHT,
            self.core.config.general.top_margin,
        );
        self.core.dpi = monitor.dpi.max(96) as f32;
        self.core.dpi_scale = scale;
        self.window.reposition(x, y, phys_w, phys_h);
        let eff_dpi = if monitor.dpi > 96 {
            monitor.dpi
        } else {
            dpi_for_window(self.window.hwnd).max(96)
        };
        let eff_scale = (eff_dpi as f32) / 96.0;
        self.core.dpi = eff_dpi as f32;
        self.core.dpi_scale = eff_scale;
        let _ = self
            .renderer
            .resize_and_set_dpi(phys_w as u32, phys_h as u32, eff_dpi as f32);
        self.fullscreen_watcher
            .set_target_monitor(monitor.handle, monitor.rect);
        self.render_if_visible();
    }

    fn reload_config(&mut self) {
        let Some(new_cfg) = ensure_and_load_config(&self.config_path) else {
            return;
        };

        let diff = diff_modules(&self.core.config.modules, &new_cfg.modules);
        for kind in diff.disabled {
            match kind {
                ModuleKind::Media => {
                    self.modules.smtc = None;
                    self.modules.loopback = None;
                    self.visualizer.set_stopped();
                    self.window.sync_media_timer(false);
                    self.renderer.update_media_visuals(
                        "",
                        "",
                        None,
                        self.core.media.art_revision + 1,
                    );
                }
                ModuleKind::Visualizer => {
                    self.modules.loopback = None;
                    self.visualizer.set_stopped();
                }
                ModuleKind::SystemOsd => {
                    self.modules.volume_osd = None;
                    self.modules.audio_devices = None;
                    self.modules.audio_mixer = None;
                    self.modules.system_osd = None;
                    let _ = set_keyboard_raw_input(self.window.hwnd, false);
                    self.sync_alert_timer_if_visible(None);
                }
                ModuleKind::PrivacyDots => {
                    self.modules.privacy = None;
                }
                ModuleKind::Ipc => {
                    self.modules.ipc = None;
                    self.window.stop_activity_timer();
                }
                ModuleKind::Timer => {
                    self.window.sync_focus_timer(None);
                }
                ModuleKind::FileShelf => {
                    self.modules.drop_shelf = None;
                    self.modules.clipboard = None;
                }
                ModuleKind::Notifications => {
                    self.modules.notifications = None;
                    self.modules.notif_access = NotificationAccessState::NotEnabled;
                }
                ModuleKind::SystemMonitor => {
                    self.sysmon.reset();
                    self.sysmon_sampling = false;
                    self.window.sync_sysmon_timer(false);
                }
                ModuleKind::Links => {}
            }
        }
        for kind in diff.enabled {
            match kind {
                ModuleKind::Media => {
                    self.modules.smtc = Some(SmtcMonitor::start(self.window.hwnd, self.bg_tx.clone()));
                }
                ModuleKind::SystemOsd => {
                    let _ = set_keyboard_raw_input(self.window.hwnd, true);
                    self.modules.volume_osd =
                        VolumeOsdMonitor::start(self.window.hwnd, self.bg_tx.clone()).ok();
                    self.modules.audio_devices =
                        AudioDeviceMonitor::start(self.window.hwnd, self.bg_tx.clone()).ok();
                    self.modules.audio_mixer = AudioMixerManager::start(
                        self.window.hwnd,
                        self.bg_tx.clone(),
                        self.os_caps.is_windows_11,
                    )
                    .ok();
                    self.modules.system_osd =
                        SystemOsdMonitor::start(self.window.hwnd, self.bg_tx.clone()).ok();
                }
                ModuleKind::PrivacyDots => {
                    self.modules.privacy =
                        PrivacyMonitor::start(self.window.hwnd, self.bg_tx.clone()).ok();
                }
                ModuleKind::Ipc => {
                    self.modules.ipc = IpcServer::start(self.window.hwnd, self.bg_tx.clone()).ok();
                }
                ModuleKind::FileShelf => {
                    self.modules.drop_shelf =
                        DropShelfTarget::register(self.window.hwnd, self.bg_tx.clone()).ok();
                    self.modules.clipboard = ClipboardListener::start(self.window.hwnd).ok();
                }
                ModuleKind::Notifications => {
                    let (mon, state) =
                        NotificationMonitor::start(self.window.hwnd, self.bg_tx.clone());
                    self.modules.notifications = mon;
                    self.modules.notif_access = state;
                }
                ModuleKind::Visualizer
                | ModuleKind::Timer
                | ModuleKind::SystemMonitor
                | ModuleKind::Links => {}
            }
        }

        if new_cfg.script_modules != self.core.config.script_modules {
            self.modules.scripts = None;
            if !new_cfg.script_modules.is_empty() {
                self.modules.scripts = Some(ScriptRunner::start(
                    &new_cfg.script_modules,
                    self.window.hwnd,
                    &self.bg_tx,
                ))
                .filter(|r| !r.is_empty());
            }
        }

        self.spring_params = SpringParams {
            stiffness: new_cfg.physics.stiffness,
            damping: new_cfg.physics.damping,
            mass: new_cfg.physics.mass,
        };
        let monitor_changed = new_cfg.general.monitor != self.core.config.general.monitor
            || new_cfg.general.top_margin != self.core.config.general.top_margin;
        let weather_changed = new_cfg.dashboard != self.core.config.dashboard;
        let hotkey_changed =
            new_cfg.general.toggle_hotkey != self.core.config.general.toggle_hotkey;
        let capture_changed =
            new_cfg.general.hide_from_capture != self.core.config.general.hide_from_capture;

        let effects = self.core.apply_config(new_cfg);
        if hotkey_changed {
            self.window
                .register_toggle_hotkey(&self.core.config.general.toggle_hotkey);
        }
        if capture_changed {
            self.window
                .set_capture_exclusion(self.core.config.general.hide_from_capture);
        }
        self.modules.sync_loopback(
            &self.core.config,
            self.core.media.playback,
            self.window.hwnd,
            &self.bg_tx,
        );
        self.apply_state_effects(effects);

        if monitor_changed {
            self.sync_monitor_layout();
        }
        if weather_changed {
            self.spawn_weather_refresh();
        }
    }
}

impl<'a> NotchAppHandler for AppState<'a> {
    fn on_event(&mut self, event: PlatformEvent) {
        match event {
            PlatformEvent::CursorMoved { x, y } => {
                if !self.core.is_visible() {
                    return;
                }
                if self.hits.captured.is_some() {
                    return;
                }
                let (lx, ly) = self.to_logical(x, y);
                let snapshot = self.make_snapshot();
                let pill = pill_rect_from_snapshot(&snapshot, CANVAS_WIDTH, TOP_PADDING);
                let bubble = bubble_rect_from_snapshot(&snapshot, CANVAS_WIDTH, TOP_PADDING);
                let hit = hit_test_island(lx, ly, pill, bubble);
                let in_drop_approach = self.core.config.modules.file_shelf
                    && is_primary_mouse_button_down()
                    && lx >= pill.x - 32.0
                    && lx <= pill.x + pill.width + 32.0
                    && ly >= 0.0
                    && ly <= pill.y + pill.height + 24.0;
                let inside = hit != IslandHit::Outside || in_drop_approach;

                self.window.set_click_through(!inside);
                self.sync_window_rgn(&snapshot, in_drop_approach);
                if !inside {
                    self.hits.cancel_interaction();
                }
                // Hovering an interactive notification/due popup pauses its countdown rather than expanding away.
                let over_interactive_popup =
                    hit == IslandHit::MainPill && self.core.is_interactive_alert_active();
                if over_interactive_popup {
                    self.pause_alert_countdown();
                } else if !inside {
                    self.resume_alert_countdown();
                }

                let expand = hit == IslandHit::MainPill && !over_interactive_popup;
                let effects = self.core.apply_hover(expand);
                self.apply_state_effects(effects);
            }
            PlatformEvent::PointerMove { x, y } => {
                if !self.core.is_visible() {
                    return;
                }
                let (lx, ly) = self.to_logical(x, y);
                let (cursor, scrub_action, dirty) = self.hits.on_pointer_move(lx, ly);
                self.window.apply_cursor(cursor == CursorKind::Pointer);
                if let Some(action) = scrub_action {
                    self.dispatch_action(action);
                } else if dirty {
                    self.render_if_visible();
                }
            }
            PlatformEvent::PointerDown { x, y } => {
                if !self.core.is_visible() {
                    return;
                }
                let (lx, ly) = self.to_logical(x, y);
                let (_hit, dirty) = self.hits.on_pointer_down(lx, ly);
                if dirty {
                    self.render_if_visible();
                }
            }
            PlatformEvent::PointerUp { x, y } => {
                if !self.core.is_visible() {
                    let _ = self.hits.cancel_interaction();
                    return;
                }
                let (lx, ly) = self.to_logical(x, y);
                let (maybe_action, dirty) = self.hits.on_pointer_up(lx, ly);
                if let Some(action) = maybe_action {
                    self.dispatch_action(action);
                } else if dirty {
                    self.render_if_visible();
                }
            }
            PlatformEvent::PointerCancel => {
                if self.hits.cancel_interaction() {
                    self.render_if_visible();
                }
            }
            PlatformEvent::MouseWheel { x, y, delta } => {
                if !self.core.is_visible() {
                    return;
                }
                let (lx, ly) = self.to_logical(x, y);
                let snapshot = self.make_snapshot();
                let pill = pill_rect_from_snapshot(&snapshot, CANVAS_WIDTH, TOP_PADDING);
                let bubble = bubble_rect_from_snapshot(&snapshot, CANVAS_WIDTH, TOP_PADDING);
                if hit_test_island(lx, ly, pill, bubble) != IslandHit::Outside {
                    match self.hits.hit_test_scroll(lx, ly) {
                        Some(ScrollTarget::TimerMinutes) => {
                            let step = if delta > 0 { 1 } else { -1 };
                            self.dispatch_action(UiAction::TimerAdjustMinutes(step));
                        }
                        Some(ScrollTarget::TodoList) => {
                            self.dispatch_action(UiAction::TodoScrollDelta(delta));
                        }
                        Some(ScrollTarget::AppVolumeRow { pid, cur_pct }) => {
                            let step = if delta > 0 { 0.05 } else { -0.05 };
                            let next = (cur_pct as f32 / 100.0 + step).clamp(0.0, 1.0);
                            self.dispatch_action(UiAction::AppVolumeSet { pid, level: next });
                        }
                        Some(ScrollTarget::AppMixerList) => {
                            self.dispatch_action(UiAction::AudioMixerScrollDelta(delta));
                        }
                        None => {
                            self.dispatch_action(UiAction::VolumeScrollDelta(delta));
                        }
                    }
                }
            }
            PlatformEvent::DragOutRequested { x, y } => {
                let (lx, ly) = self.to_logical(x, y);
                let chip_idx = self.hits.hit_test(lx, ly).and_then(|region| match region.id {
                    ControlId::ShelfChip(idx) => Some(Some(idx)),
                    _ => None,
                });
                self.hits.cancel_interaction();
                if let Some(target_idx) = chip_idx {
                    self.dispatch_action(UiAction::ShelfStartDragOut(target_idx));
                }
            }
            PlatformEvent::ForegroundAppChanged => {
                if self.core.is_visible() {
                    self.window.assert_topmost();
                }
            }
            PlatformEvent::FullscreenChanged(is_fs) => {
                let effects = self.core.apply_fullscreen(is_fs);
                self.apply_state_effects(effects);
            }
            PlatformEvent::DpiChanged {
                dpi,
                rect_x,
                rect_y,
            } => {
                let scale = (dpi.max(96) as f32) / 96.0;
                self.core.dpi = dpi.max(96) as f32;
                self.core.dpi_scale = scale;
                let phys_w = (CANVAS_WIDTH * scale).round().max(1.0) as i32;
                let phys_h = (CANVAS_HEIGHT * scale).round().max(1.0) as i32;
                self.window.reposition(rect_x, rect_y, phys_w, phys_h);
                let _ = self
                    .renderer
                    .resize_and_set_dpi(phys_w as u32, phys_h as u32, dpi as f32);
                self.render_if_visible();
            }
            PlatformEvent::MonitorLayoutChanged => {
                self.sync_monitor_layout();
            }
            PlatformEvent::ConfigFileChanged | PlatformEvent::TrayReloadRequested => {
                self.reload_config();
            }
            PlatformEvent::MediaMetadataUpdated(track) => {
                if self.core.apply_media_metadata(track) {
                    let (title, artist, bytes) = match &self.core.media.track {
                        Some(t) => (
                            t.title.as_str(),
                            t.artist.as_str(),
                            t.album_art.as_deref(),
                        ),
                        None => ("", "", None),
                    };
                    self.renderer.update_media_visuals(
                        title,
                        artist,
                        bytes,
                        self.core.media.art_revision,
                    );
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::MediaPlaybackChanged(playback) => {
                if self.core.apply_playback(playback, Instant::now()) {
                    self.sync_media_runtime();
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::MediaTimeline {
                position_ms,
                duration_ms,
            } => {
                let changed = self
                    .core
                    .apply_media_timeline(position_ms, duration_ms, Instant::now());
                self.sync_media_runtime();
                if changed {
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::MediaTick => {
                if self.core.tick_media_second(Instant::now()) {
                    self.render_if_visible();
                }
            }
            PlatformEvent::MediaSessionsChanged {
                count,
                active_index,
                app_name,
            } => {
                if self.core.apply_media_sessions(count, active_index, app_name) {
                    self.render_if_visible();
                }
            }
            PlatformEvent::AudioOutputChanged {
                device_name,
                is_bluetooth,
            } => {
                if let Some(ref mut vo) = self.modules.volume_osd {
                    vo.rebind_default_render();
                }
                if !self.core.config.modules.system_osd {
                    return;
                }
                if let Some(dur) = self
                    .core
                    .apply_audio_output_changed(device_name, is_bluetooth)
                {
                    self.sync_alert_timer_if_visible(Some(dur));
                }
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::MicMuteChanged { muted } => {
                if let Some(dur) = self.core.apply_mic_mute(muted) {
                    self.sync_alert_timer_if_visible(Some(dur));
                }
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::AudioPcmFrame {
                samples,
                sample_rate,
            } => {
                if self.core.config.modules.visualizer
                    && self.core.media.playback == PlaybackState::Playing
                {
                    self.visualizer.push_pcm_samples(&samples, sample_rate);
                }
            }
            PlatformEvent::VolumeSynced { level, muted } => {
                self.core.sync_volume(level, muted);
                self.render_if_visible();
            }
            PlatformEvent::VolumeChanged { level, muted } => {
                if !self.core.config.modules.system_osd {
                    return;
                }
                if let Some(dur) = self.core.apply_volume(level, muted) {
                    self.sync_alert_timer_if_visible(Some(dur));
                }
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::AudioDeviceListUpdated(devices) => {
                if self.core.apply_audio_devices(devices) {
                    self.render_if_visible();
                }
            }
            PlatformEvent::AudioSessionsUpdated(sessions) => {
                if self.core.apply_audio_sessions(sessions) {
                    self.render_if_visible();
                }
            }
            PlatformEvent::BrightnessChanged(percent) => {
                if !self.core.config.modules.system_osd {
                    return;
                }
                if let Some(dur) = self.core.apply_brightness(percent) {
                    self.sync_alert_timer_if_visible(Some(dur));
                }
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::CapsLockChanged(enabled) => {
                if !self.core.config.modules.system_osd {
                    return;
                }
                if let Some(dur) = self.core.apply_caps_lock(enabled) {
                    self.sync_alert_timer_if_visible(Some(dur));
                }
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::PowerStatusChanged { percent, charging } => {
                if !self.core.config.modules.system_osd {
                    return;
                }
                if let Some(dur) = self.core.apply_power_status(percent, charging) {
                    self.sync_alert_timer_if_visible(Some(dur));
                }
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::AlertExpired => {
                let next = self.core.advance_alert();
                self.sync_alert_timer_if_visible(next);
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::PrivacyChanged {
                camera,
                mic,
                mic_app,
            } => {
                let (changed, dur) = self.core.apply_privacy(camera, mic, mic_app);
                if let Some(d) = dur {
                    self.sync_alert_timer_if_visible(Some(d));
                }
                if changed || dur.is_some() {
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::WeatherUpdated(w) => {
                self.core.apply_weather(w);
                self.render_if_visible();
            }
            PlatformEvent::WeatherTick => {
                self.core.apply_local_date(local_calendar_date());
                self.spawn_weather_refresh();
            }
            PlatformEvent::ActivityReceived(payload) => {
                if !self.core.config.modules.ipc {
                    return;
                }
                let now = self.now_ms();
                self.core.apply_activity(payload, now);
                self.reschedule_activity_timer();
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::ActivityTick => {
                let now = self.now_ms();
                let changed = self.core.prune_expired_activities(now);
                self.reschedule_activity_timer();
                if changed {
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::ScriptModuleUpdated { id, payload } => {
                self.core.apply_script_output(id, payload);
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::TimerTick => {
                let cmds = self.core.sync_timer(Instant::now());
                self.execute_commands(cmds);
            }
            PlatformEvent::SysMonTick => {
                if !self.core.is_visible() {
                    self.sync_sysmon();
                    return;
                }
                let now_epoch = local_epoch_secs();
                if let Some(due_dur) = self.core.check_due_todos(now_epoch) {
                    save_todos_to_disk(&self.todos_path, &self.core.todos);
                    self.sync_alert_timer_if_visible(Some(due_dur));
                    self.window.play_chime();
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
                if self.core.config.modules.system_monitor {
                    let sample = self.sysmon.sample();
                    self.core.apply_sysmon_sample(sample, Instant::now());
                    // Zero-render rule: only redraw when Stats is actively visible on screen.
                    if self.core.is_sysmon_active() {
                        self.render_if_visible();
                    }
                } else {
                    self.sync_sysmon();
                }
            }
            PlatformEvent::LinkSaved(link) => {
                self.core.apply_link_saved(link);
                save_config_to_disk(&self.config_path, &self.core.config);
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::TodoAdded {
                title,
                due_epoch_secs,
                due_label,
            } => {
                if self.core.apply_todo_added(title, due_epoch_secs, due_label) {
                    save_todos_to_disk(&self.todos_path, &self.core.todos);
                    self.sync_sysmon();
                    self.render_if_visible();
                }
            }
            PlatformEvent::TrayToggleTimerRequested => {
                if !self.core.config.modules.timer {
                    return;
                }
                self.dispatch_action(UiAction::TimerToggle);
            }
            PlatformEvent::TrayToggleCaptureExclusion => {
                if !self.os_caps.supports_exclude_from_capture {
                    return;
                }
                self.core.config.general.hide_from_capture =
                    !self.core.config.general.hide_from_capture;
                self.window
                    .set_capture_exclusion(self.core.config.general.hide_from_capture);
                save_config_to_disk(&self.config_path, &self.core.config);
            }
            PlatformEvent::TrayEnableNotificationsRequested => {
                open_windows_notification_settings();
            }
            PlatformEvent::ShelfDragState(hovering) => {
                if !self.core.config.modules.file_shelf {
                    return;
                }
                if self.core.shelf.drag_hovering != hovering {
                    self.core.shelf.drag_hovering = hovering;
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::FilesDropped(paths) => {
                if !self.core.config.modules.file_shelf {
                    return;
                }
                if let Some(dur) = self.core.apply_files_dropped(paths) {
                    self.sync_alert_timer_if_visible(Some(dur));
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                } else {
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::NotificationReceived(notif) => {
                if !self.core.config.modules.notifications {
                    return;
                }
                if let Some(dur) = self.core.push_alert(TransientAlert::Notification(notif)) {
                    self.sync_alert_timer_if_visible(Some(dur));
                }
                self.springs.set_targets(self.core.target());
                self.render_if_visible();
            }
            PlatformEvent::NotificationRemoved(id) => {
                if let Some(next_timer) = self.core.remove_notification(id) {
                    self.sync_alert_timer_if_visible(next_timer);
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::ClipboardChanged => {
                if !self.core.config.modules.file_shelf || !self.core.shelf.auto_capture {
                    return;
                }
                let entries = capture_clipboard_on_update();
                if !entries.is_empty() {
                    if let Some(dur) = self.core.apply_clipboard_captured(entries) {
                        self.sync_alert_timer_if_visible(Some(dur));
                    }
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                }
            }
            PlatformEvent::ShelfFlashExpired => {
                if self.core.shelf.copied_flash_id.take().is_some() {
                    self.render_if_visible();
                }
            }
            PlatformEvent::TrayToggleHideRequested | PlatformEvent::HotkeyToggleHide => {
                let effects = self.core.toggle_user_hidden();
                if self.core.is_hidden_fullscreen() {
                    if !self.hwnd_hidden {
                        self.suspend_idle_work();
                    }
                    return;
                }
                self.sync_sysmon();
                if effects.visible {
                    self.resume_from_hide();
                    self.springs.set_targets(self.core.target());
                    self.render_if_visible();
                } else {
                    self.window.set_click_through(true);
                    self.hits.cancel_interaction();
                    self.springs.set_targets(self.core.target());
                    let snapshot = self.make_snapshot();
                    let _ = self
                        .renderer
                        .render(&snapshot, &self.core.theme, &mut self.hits);
                }
            }
            PlatformEvent::TrayExitRequested => {
                self.core.handle_event(event);
                self.window.close();
            }
        }
    }

    fn on_wake(&mut self) {
        while let Ok(ev) = self.bg_rx.try_recv() {
            self.on_event(ev);
        }
    }

    fn on_frame(&mut self, dt: f32) -> bool {
        self.on_wake();

        if self.core.is_hidden_fullscreen() {
            return false;
        }
        if self.core.hidden_user {
            if self.hwnd_hidden {
                return false;
            }
            if dt <= 0.0 {
                return self.springs.any_active();
            }
            self.springs.step_all(self.spring_params, dt);
            let snapshot = self.make_snapshot();
            let _ = self
                .renderer
                .render(&snapshot, &self.core.theme, &mut self.hits);
            if self.springs.any_active() {
                return true;
            }
            self.suspend_idle_work();
            return false;
        }

        let media_extrapolating = self.core.hovered
            && matches!(self.core.resolved_card(), CardKind::Media | CardKind::Dashboard)
            && self.core.media.is_extrapolating();
        let seek_hover_target = if self.core.hovered
            && (self.hits.hovered == Some(ControlId::MediaSeekBar)
                || self.hits.captured == Some(ControlId::MediaSeekBar))
        {
            1.0
        } else {
            0.0
        };
        let alert_bar_active = self.core.is_interactive_alert_active()
            && self.alert_started_at.is_some()
            && self.alert_total_ms > 0;
        let seek_hover_anim = (seek_hover_target - self.seek_bar_hover_t).abs() > 0.01;
        if dt <= 0.0 {
            return self.springs.any_active()
                || self.visualizer.is_active()
                || self.core.is_sysmon_active()
                || media_extrapolating
                || seek_hover_anim
                || alert_bar_active
                || self.renderer.has_active_transitions();
        }

        if seek_hover_anim {
            let alpha = 1.0 - (-16.0 * dt.clamp(0.0, 0.033)).exp();
            self.seek_bar_hover_t += (seek_hover_target - self.seek_bar_hover_t) * alpha;
            if (seek_hover_target - self.seek_bar_hover_t).abs() <= 0.01 {
                self.seek_bar_hover_t = seek_hover_target;
            }
        } else {
            self.seek_bar_hover_t = seek_hover_target;
        }
        let seek_still_active = (seek_hover_target - self.seek_bar_hover_t).abs() > 0.01;

        self.springs.step_all(self.spring_params, dt);
        let vis_active = self.visualizer.step_bars(dt);
        if self.core.is_sysmon_active() {
            self.sysmon_anim.step(
                &self.core.sysmon.disk_mb_s_hist,
                &self.core.sysmon.net_kbps_hist,
                dt,
            );
        }
        let snapshot = self.make_snapshot();
        self.sync_window_rgn(&snapshot, false);
        let _ = self
            .renderer
            .render(&snapshot, &self.core.theme, &mut self.hits);
        self.springs.any_active()
            || vis_active
            || self.core.is_sysmon_active()
            || media_extrapolating
            || seek_still_active
            || alert_bar_active
            || self.renderer.has_active_transitions()
    }

    fn should_drag_out_on_down(&self, x: f32, y: f32) -> bool {
        let (lx, ly) = self.to_logical(x, y);
        self.hits
            .hit_test(lx, ly)
            .is_some_and(|region| region.draggable)
    }

    fn hit_test_island_client(&self, x: f32, y: f32) -> bool {
        if !self.core.is_visible() {
            return false;
        }
        let (lx, ly) = self.to_logical(x, y);
        let snapshot = self.make_snapshot();
        let pill = pill_rect_from_snapshot(&snapshot, CANVAS_WIDTH, TOP_PADDING);
        let bubble = bubble_rect_from_snapshot(&snapshot, CANVAS_WIDTH, TOP_PADDING);
        hit_test_island(lx, ly, pill, bubble) != IslandHit::Outside
    }

    fn is_pointer_cursor(&self) -> bool {
        self.hits.active_cursor() == CursorKind::Pointer
    }

    fn is_user_hidden(&self) -> bool {
        self.core.hidden_user
    }

    fn is_capture_excluded(&self) -> bool {
        self.os_caps.supports_exclude_from_capture && self.core.config.general.hide_from_capture
    }

    fn capture_exclusion_supported(&self) -> bool {
        self.os_caps.supports_exclude_from_capture
    }

    fn notification_tray_hint(&self) -> Option<&'static str> {
        if self.core.config.modules.notifications {
            self.modules.notif_access.tray_hint()
        } else {
            None
        }
    }
}

fn main() -> Result<()> {
    enable_per_monitor_dpi_v2();
    let _ole = OleGuard::init()?;

    let os_caps = OsCaps::detect();
    eprintln!(
        "ly-notch: OS Windows {}.{} build {} (win11={}, capture_exclude={}, sparse_pkg={})",
        os_caps.major,
        os_caps.minor,
        os_caps.build,
        os_caps.is_windows_11,
        os_caps.supports_exclude_from_capture,
        os_caps.supports_sparse_package
    );

    let config_path = default_config_path();
    let todos_path = default_todos_path();
    let config: NotchConfig = ensure_and_load_config(&config_path).unwrap_or_default();

    let mut core = NotchCore::default();
    core.theme = config.theme.to_theme_config();
    core.weather.city = config.dashboard.city.clone();
    core.popups.notification_ttl_ms = config.general.notification_ttl_ms;
    core.config = config;
    core.todos = load_todos_from_disk(&todos_path);
    core.now_epoch_secs = local_epoch_secs();
    core.apply_local_date(local_calendar_date());

    let spring_params = SpringParams {
        stiffness: core.config.physics.stiffness,
        damping: core.config.physics.damping,
        mass: core.config.physics.mass,
    };

    let monitor = select_target_monitor(&core.config.general.monitor)
        .expect("at least one display monitor must be available");
    let (win_x, win_y, phys_w, phys_h, scale) = compute_notch_window_rect(
        &monitor,
        CANVAS_WIDTH,
        CANVAS_HEIGHT,
        core.config.general.top_margin,
    );
    core.dpi = monitor.dpi.max(96) as f32;
    core.dpi_scale = scale;

    let window = NotchWindow::create(win_x, win_y, phys_w, phys_h)?;
    window.register_toggle_hotkey(&core.config.general.toggle_hotkey);
    let mut renderer = Renderer::new(
        window.hwnd,
        phys_w as u32,
        phys_h as u32,
        monitor.dpi as f32,
        &core.theme,
    )?;

    let (bg_tx, bg_rx) = mpsc::channel();
    let fullscreen_watcher =
        FullscreenWatcher::install(window.hwnd, monitor.handle, monitor.rect, bg_tx.clone());
    let _config_watcher = ConfigWatcher::start(&config_path, window.hwnd, bg_tx.clone())?;
    let modules = ModuleHandles::init_enabled(
        &core.config,
        window.hwnd,
        &bg_tx,
        os_caps.is_windows_11,
    );

    let springs = NotchSprings::from_core(&core);
    let visualizer = AudioVisualizer::default();
    let mut hits = HitRegistry::default();
    let initial_snapshot = UiSnapshot {
        width: springs.width.value,
        height: springs.height.value,
        corner_radius: springs.corner_radius.value,
        content_opacity: springs.content_opacity.value.clamp(0.0, 1.0),
        offset_x: springs.offset_x.value,
        bubble_width: springs.bubble_width.value,
        bubble_offset_x: springs.bubble_offset_x.value,
        bubble_opacity: springs.bubble_opacity.value,
        hovered: core.hovered,
        active_card: core.resolved_card(),
        primary_compact: core.resolve_compact_slots().0,
        secondary_bubble: core.secondary_bubble_snapshot(),
        available_cards: core.available_cards(),
        bars: visualizer.bars,
        active_alert: core.popups.active.clone(),
        battery: core.battery,
        privacy: core.privacy.clone(),
        timer: core.timer_snapshot(),
        todos: core.todos.items.clone(),
        todo_open_count: core.todos.open_count(),
        todo_scroll: core.todo_scroll,
        now_epoch_secs: core.now_epoch_secs,
        shelf: core.shelf_snapshot(),
        calendar_today: core.calendar_today,
        calendar_view: core.calendar_view,
        weather: core.weather.clone(),
        ..UiSnapshot::default()
    };
    window.show_noactivate();
    renderer.render(&initial_snapshot, &core.theme, &mut hits)?;
    window.set_capture_exclusion(core.config.general.hide_from_capture);

    let mut app = AppState {
        core,
        springs,
        spring_params,
        visualizer,
        sysmon: SysMonCollector::new(),
        sysmon_anim: SysMonAnimator::default(),
        hits,
        renderer,
        window: &window,
        fullscreen_watcher: &fullscreen_watcher,
        modules,
        os_caps,
        config_path,
        todos_path,
        start_instant: Instant::now(),
        sysmon_sampling: false,
        hwnd_hidden: false,
        seek_bar_hover_t: 0.0,
        alert_total_ms: 0,
        alert_remaining_ms: 0,
        alert_started_at: None,
        bg_tx,
        bg_rx,
    };
    app.sync_window_rgn(&initial_snapshot, false);
    window.set_click_through(true);
    app.sync_sysmon();
    app.spawn_weather_refresh();
    window.sync_weather_timer(true);

    run_event_loop(&window, &mut app);
    Ok(())
}
