#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod platform;
mod ui;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::core::Result;

use crate::core::config::NotchConfig;
use crate::core::events::PlatformEvent;
use crate::core::state::{
    NotchCore, StateEffects, CANVAS_MAX_HEIGHT, CANVAS_MAX_WIDTH, TOP_PADDING,
};
use crate::platform::config_watcher::{
    default_config_path, ensure_and_load_config, ConfigWatcher,
};
use crate::platform::display::{
    compute_notch_window_rect, enable_per_monitor_dpi_v2, select_target_monitor,
};
use crate::platform::fullscreen::FullscreenWatcher;
use crate::platform::window::{run_event_loop, NotchAppHandler, NotchWindow};
use crate::ui::geometry::{hit_test_pill, pill_rect_from_snapshot};
use crate::ui::renderer::Renderer;
use crate::ui::spring::{NotchSprings, SpringParams};

struct ComGuard;

impl ComGuard {
    fn init() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

struct AppState<'a> {
    core: NotchCore,
    springs: NotchSprings,
    spring_params: SpringParams,
    renderer: Renderer,
    window: &'a NotchWindow,
    fullscreen_watcher: &'a FullscreenWatcher,
    config_path: PathBuf,
    bg_rx: Receiver<PlatformEvent>,
}

impl<'a> AppState<'a> {
    fn apply_state_effects(&mut self, effects: StateEffects) {
        if effects.visibility_changed {
            self.window.set_visible(effects.visible);
            if !effects.visible {
                self.window.set_click_through(true);
            }
        }

        if effects.targets_changed {
            self.springs.set_targets(self.core.target());
        }

        if effects.visible && (effects.visibility_changed || effects.targets_changed) {
            let snapshot = self.springs.snapshot(self.core.hovered);
            let _ = self.renderer.render(&snapshot, &self.core.theme);
        }
    }

    fn sync_monitor_layout(&mut self) {
        let Some(monitor) = select_target_monitor(&self.core.config.general.monitor) else {
            return;
        };
        let (x, y, phys_w, phys_h, scale) = compute_notch_window_rect(
            &monitor,
            CANVAS_MAX_WIDTH,
            CANVAS_MAX_HEIGHT,
            self.core.config.general.top_margin,
        );
        self.core.dpi_scale = scale;
        self.window.reposition(x, y, phys_w, phys_h);
        let _ = self
            .renderer
            .resize_and_set_dpi(phys_w as u32, phys_h as u32, monitor.dpi as f32);
        self.fullscreen_watcher
            .set_target_monitor(monitor.handle, monitor.rect);
        if self.core.is_visible() {
            let snapshot = self.springs.snapshot(self.core.hovered);
            let _ = self.renderer.render(&snapshot, &self.core.theme);
        }
    }

    fn reload_config(&mut self) {
        let Some(new_cfg) = ensure_and_load_config(&self.config_path) else {
            return;
        };
        self.spring_params = SpringParams {
            stiffness: new_cfg.physics.stiffness,
            damping: new_cfg.physics.damping,
            mass: new_cfg.physics.mass,
        };
        let monitor_changed = new_cfg.general.monitor != self.core.config.general.monitor
            || new_cfg.general.top_margin != self.core.config.general.top_margin;

        let effects = self.core.apply_config(new_cfg);
        self.apply_state_effects(effects);

        if monitor_changed {
            self.sync_monitor_layout();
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
                let logical_x = x / self.core.dpi_scale.max(0.5);
                let logical_y = y / self.core.dpi_scale.max(0.5);
                let snapshot = self.springs.snapshot(self.core.hovered);
                let pill = pill_rect_from_snapshot(&snapshot, CANVAS_MAX_WIDTH, TOP_PADDING);
                let inside = hit_test_pill(logical_x, logical_y, pill);

                self.window.set_click_through(!inside);
                let effects = self.core.apply_hover(inside);
                self.apply_state_effects(effects);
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
                self.core.dpi_scale = scale;
                let phys_w = (CANVAS_MAX_WIDTH * scale).round().max(1.0) as i32;
                let phys_h = (CANVAS_MAX_HEIGHT * scale).round().max(1.0) as i32;
                self.window.reposition(rect_x, rect_y, phys_w, phys_h);
                let _ = self
                    .renderer
                    .resize_and_set_dpi(phys_w as u32, phys_h as u32, dpi as f32);
                if self.core.is_visible() {
                    let snapshot = self.springs.snapshot(self.core.hovered);
                    let _ = self.renderer.render(&snapshot, &self.core.theme);
                }
            }
            PlatformEvent::MonitorLayoutChanged => {
                self.sync_monitor_layout();
            }
            PlatformEvent::ConfigFileChanged | PlatformEvent::TrayReloadRequested => {
                self.reload_config();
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

        if !self.core.is_visible() {
            return false;
        }

        if dt <= 0.0 {
            return self.springs.any_active();
        }

        self.springs.step_all(self.spring_params, dt);
        let snapshot = self.springs.snapshot(self.core.hovered);
        let _ = self.renderer.render(&snapshot, &self.core.theme);
        self.springs.any_active()
    }
}

fn main() -> Result<()> {
    enable_per_monitor_dpi_v2();
    let _com = ComGuard::init()?;

    let config_path = default_config_path();
    let config: NotchConfig = ensure_and_load_config(&config_path).unwrap_or_default();

    let mut core = NotchCore::default();
    core.theme = config.theme.to_theme_config();
    core.config = config;

    let spring_params = SpringParams {
        stiffness: core.config.physics.stiffness,
        damping: core.config.physics.damping,
        mass: core.config.physics.mass,
    };

    let monitor = select_target_monitor(&core.config.general.monitor)
        .expect("at least one display monitor must be available");
    let (win_x, win_y, phys_w, phys_h, scale) = compute_notch_window_rect(
        &monitor,
        CANVAS_MAX_WIDTH,
        CANVAS_MAX_HEIGHT,
        core.config.general.top_margin,
    );
    core.dpi_scale = scale;

    let window = NotchWindow::create(win_x, win_y, phys_w, phys_h)?;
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
    let _config_watcher = ConfigWatcher::start(&config_path, window.hwnd, bg_tx)?;

    let springs = NotchSprings::from_core(&core);
    let initial_snapshot = springs.snapshot(core.hovered);
    renderer.render(&initial_snapshot, &core.theme)?;

    let frame_waitable = renderer.frame_waitable();
    let mut app = AppState {
        core,
        springs,
        spring_params,
        renderer,
        window: &window,
        fullscreen_watcher: &fullscreen_watcher,
        config_path,
        bg_rx,
    };

    run_event_loop(&window, frame_waitable, &mut app);
    Ok(())
}
