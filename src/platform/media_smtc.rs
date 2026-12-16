use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, SessionsChangedEventArgs, TimelinePropertiesChangedEventArgs,
};
use windows::Storage::Streams::{DataReader, InputStreamOptions};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::core::events::{MediaControlAction, MediaTrack, PlatformEvent, PlaybackState};
use crate::platform::window::WM_APP_WAKE;

enum SmtcCmd {
    RefreshManager,
    RefreshSession,
    CycleSession,
    Control(MediaControlAction),
    SeekRatio(f32),
    Shutdown,
}

pub struct SmtcMonitor {
    cmd_tx: Sender<SmtcCmd>,
    thread: Option<JoinHandle<()>>,
}

impl SmtcMonitor {
    pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<SmtcCmd>();
        let worker_tx = cmd_tx.clone();
        let hwnd_raw = hwnd.0 as usize;

        let thread = thread::Builder::new()
            .name("ly-notch-smtc".to_string())
            .spawn(move || {
                smtc_worker(
                    HWND(hwnd_raw as *mut std::ffi::c_void),
                    event_tx,
                    worker_tx,
                    cmd_rx,
                );
            })
            .expect("spawn SMTC worker thread");

        Self {
            cmd_tx,
            thread: Some(thread),
        }
    }

    pub fn send_control(&self, action: MediaControlAction) {
        let _ = self.cmd_tx.send(SmtcCmd::Control(action));
    }

    pub fn send_seek_ratio(&self, ratio: f32) {
        let _ = self.cmd_tx.send(SmtcCmd::SeekRatio(ratio));
    }

    pub fn cycle_session(&self) {
        let _ = self.cmd_tx.send(SmtcCmd::CycleSession);
    }
}

impl Drop for SmtcMonitor {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(SmtcCmd::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

struct ActiveSession {
    session: GlobalSystemMediaTransportControlsSession,
    aumid: String,
    props_token: EventRegistrationToken,
    playback_token: EventRegistrationToken,
    timeline_token: EventRegistrationToken,
}

impl ActiveSession {
    fn detach(self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.props_token);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback_token);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.timeline_token);
    }
}

fn smtc_worker(
    hwnd: HWND,
    event_tx: Sender<PlatformEvent>,
    self_tx: Sender<SmtcCmd>,
    cmd_rx: mpsc::Receiver<SmtcCmd>,
) {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();

    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        if com_ok {
            unsafe { CoUninitialize() };
        }
        return;
    };
    let Ok(manager) = op.get() else {
        if com_ok {
            unsafe { CoUninitialize() };
        }
        return;
    };

    let mgr_tx = self_tx.clone();
    let mgr_token = manager
        .CurrentSessionChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSessionManager,
            CurrentSessionChangedEventArgs,
        >::new(move |_, _| {
            let _ = mgr_tx.send(SmtcCmd::RefreshManager);
            Ok(())
        }))
        .ok();

    let sess_tx = self_tx.clone();
    let sess_token = manager
        .SessionsChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSessionManager,
            SessionsChangedEventArgs,
        >::new(move |_, _| {
            let _ = sess_tx.send(SmtcCmd::RefreshManager);
            Ok(())
        }))
        .ok();

    let mut active: Option<ActiveSession> = None;
    let mut preferred_aumid: Option<String> = None;
    attach_selected_session(
        &manager,
        &mut active,
        &mut preferred_aumid,
        &self_tx,
        &event_tx,
        hwnd,
    );

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            SmtcCmd::RefreshManager => {
                attach_selected_session(
                    &manager,
                    &mut active,
                    &mut preferred_aumid,
                    &self_tx,
                    &event_tx,
                    hwnd,
                );
            }
            SmtcCmd::RefreshSession => {
                if let Some(ref current) = active {
                    emit_session_state(&current.session, &event_tx, hwnd);
                }
            }
            SmtcCmd::CycleSession => {
                let sessions = list_sessions(&manager);
                if sessions.len() > 1 {
                    let cur_idx = active
                        .as_ref()
                        .and_then(|cur| sessions.iter().position(|(id, _)| id == &cur.aumid))
                        .unwrap_or(0);
                    let next_idx = (cur_idx + 1) % sessions.len();
                    preferred_aumid = Some(sessions[next_idx].0.clone());
                    attach_selected_session(
                        &manager,
                        &mut active,
                        &mut preferred_aumid,
                        &self_tx,
                        &event_tx,
                        hwnd,
                    );
                }
            }
            SmtcCmd::Control(action) => {
                if let Some(ref current) = active {
                    match action {
                        MediaControlAction::TogglePlayPause => {
                            if let Ok(op) = current.session.TryTogglePlayPauseAsync() {
                                let _ = op.get();
                            }
                        }
                        MediaControlAction::Next => {
                            if let Ok(op) = current.session.TrySkipNextAsync() {
                                let _ = op.get();
                            }
                        }
                        MediaControlAction::Previous => {
                            if let Ok(op) = current.session.TrySkipPreviousAsync() {
                                let _ = op.get();
                            }
                        }
                    }
                }
            }
            SmtcCmd::SeekRatio(ratio) => {
                if let Some(ref current) = active {
                    if let Ok(tl) = current.session.GetTimelineProperties() {
                        let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
                        let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
                        if end > start {
                            let target =
                                start + ((end - start) as f64 * (ratio.clamp(0.0, 1.0) as f64)).round() as i64;
                            if let Ok(op) = current.session.TryChangePlaybackPositionAsync(target) {
                                let _ = op.get();
                            }
                            emit_timeline(&current.session, &event_tx, hwnd);
                        }
                    }
                }
            }
            SmtcCmd::Shutdown => break,
        }
    }

    if let Some(prev) = active.take() {
        prev.detach();
    }
    if let Some(token) = sess_token {
        let _ = manager.RemoveSessionsChanged(token);
    }
    if let Some(token) = mgr_token {
        let _ = manager.RemoveCurrentSessionChanged(token);
    }
    if com_ok {
        unsafe { CoUninitialize() };
    }
}

fn list_sessions(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
) -> Vec<(String, GlobalSystemMediaTransportControlsSession)> {
    let Ok(vec) = manager.GetSessions() else {
        return manager
            .GetCurrentSession()
            .ok()
            .map(|s| {
                let id = s
                    .SourceAppUserModelId()
                    .map(|v| v.to_string())
                    .unwrap_or_default();
                vec![(id, s)]
            })
            .unwrap_or_default();
    };
    let count = vec.Size().unwrap_or(0);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Ok(sess) = vec.GetAt(i) {
            let id = sess
                .SourceAppUserModelId()
                .map(|v| v.to_string())
                .unwrap_or_default();
            out.push((id, sess));
        }
    }
    out
}

fn attach_selected_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    active: &mut Option<ActiveSession>,
    preferred_aumid: &mut Option<String>,
    cmd_tx: &Sender<SmtcCmd>,
    event_tx: &Sender<PlatformEvent>,
    hwnd: HWND,
) {
    let sessions = list_sessions(manager);
    if sessions.is_empty() {
        if let Some(prev) = active.take() {
            prev.detach();
        }
        *preferred_aumid = None;
        let _ = event_tx.send(PlatformEvent::MediaSessionsChanged {
            count: 0,
            active_index: 0,
            app_name: String::new(),
        });
        let _ = event_tx.send(PlatformEvent::MediaMetadataUpdated(None));
        let _ = event_tx.send(PlatformEvent::MediaPlaybackChanged(PlaybackState::Stopped));
        let _ = event_tx.send(PlatformEvent::MediaTimeline {
            position_ms: 0,
            duration_ms: 0,
        });
        wake_ui(hwnd);
        return;
    }

    let current_id = manager
        .GetCurrentSession()
        .ok()
        .and_then(|s| s.SourceAppUserModelId().ok())
        .map(|s| s.to_string());

    let idx = preferred_aumid
        .as_ref()
        .and_then(|pref| sessions.iter().position(|(id, _)| id == pref))
        .or_else(|| {
            *preferred_aumid = None;
            current_id
                .as_ref()
                .and_then(|cid| sessions.iter().position(|(id, _)| id == cid))
        })
        .unwrap_or(0);

    let (aumid, session) = &sessions[idx];
    let app_name = friendly_app_name(aumid);
    let _ = event_tx.send(PlatformEvent::MediaSessionsChanged {
        count: sessions.len(),
        active_index: idx,
        app_name,
    });

    if active.as_ref().is_some_and(|cur| cur.aumid == *aumid) {
        if let Some(cur) = active.as_ref() {
            emit_session_state(&cur.session, event_tx, hwnd);
        }
        return;
    }

    if let Some(prev) = active.take() {
        prev.detach();
    }

    let props_tx = cmd_tx.clone();
    let props_token = session
        .MediaPropertiesChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            MediaPropertiesChangedEventArgs,
        >::new(move |_, _| {
            let _ = props_tx.send(SmtcCmd::RefreshSession);
            Ok(())
        }))
        .unwrap_or_default();

    let pb_tx = cmd_tx.clone();
    let pb_token = session
        .PlaybackInfoChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            PlaybackInfoChangedEventArgs,
        >::new(move |_, _| {
            let _ = pb_tx.send(SmtcCmd::RefreshSession);
            Ok(())
        }))
        .unwrap_or_default();

    let tl_tx = cmd_tx.clone();
    let timeline_token = session
        .TimelinePropertiesChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            TimelinePropertiesChangedEventArgs,
        >::new(move |_, _| {
            let _ = tl_tx.send(SmtcCmd::RefreshSession);
            Ok(())
        }))
        .unwrap_or_default();

    emit_session_state(session, event_tx, hwnd);
    *active = Some(ActiveSession {
        session: session.clone(),
        aumid: aumid.clone(),
        props_token,
        playback_token: pb_token,
        timeline_token,
    });
}

fn emit_timeline(
    session: &GlobalSystemMediaTransportControlsSession,
    event_tx: &Sender<PlatformEvent>,
    hwnd: HWND,
) {
    let (position_ms, duration_ms) = session
        .GetTimelineProperties()
        .ok()
        .map(|tl| {
            let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
            let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
            let dur_ticks = (end - start).max(0);
            let pos_ticks = (pos - start).clamp(0, dur_ticks);
            ((pos_ticks / 10_000) as u64, (dur_ticks / 10_000) as u64)
        })
        .unwrap_or((0, 0));

    let _ = event_tx.send(PlatformEvent::MediaTimeline {
        position_ms,
        duration_ms,
    });
    wake_ui(hwnd);
}

fn emit_session_state(
    session: &GlobalSystemMediaTransportControlsSession,
    event_tx: &Sender<PlatformEvent>,
    hwnd: HWND,
) {
    let source_app = session
        .SourceAppUserModelId()
        .map(|s| friendly_app_name(&s.to_string()))
        .unwrap_or_else(|_| "Media".to_string());

    let playback = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(map_playback_status)
        .unwrap_or(PlaybackState::Stopped);

    let track = session
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .map(|props| {
            let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
            let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
            let album_art = props
                .Thumbnail()
                .ok()
                .and_then(|thumb| thumb.OpenReadAsync().ok())
                .and_then(|op| op.get().ok())
                .and_then(|stream| read_stream_bytes(&stream));

            MediaTrack {
                title,
                artist,
                album_art,
                source_app,
            }
        });

    let _ = event_tx.send(PlatformEvent::MediaMetadataUpdated(track));
    let _ = event_tx.send(PlatformEvent::MediaPlaybackChanged(playback));
    emit_timeline(session, event_tx, hwnd);
}

fn friendly_app_name(aumid: &str) -> String {
    let candidate = aumid.rsplit('!').next().unwrap_or(aumid);
    let no_exe = candidate
        .strip_suffix(".exe")
        .or_else(|| candidate.strip_suffix(".EXE"))
        .unwrap_or(candidate);
    let cleaned = no_exe
        .split('.')
        .next()
        .unwrap_or(no_exe)
        .trim();
    if cleaned.is_empty() {
        return "Media".to_string();
    }
    let mut chars = cleaned.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Media".to_string(),
    }
}

fn map_playback_status(
    status: GlobalSystemMediaTransportControlsSessionPlaybackStatus,
) -> PlaybackState {
    match status {
        GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing => PlaybackState::Playing,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused => PlaybackState::Paused,
        _ => PlaybackState::Stopped,
    }
}

fn read_stream_bytes(stream: &windows::Storage::Streams::IRandomAccessStreamWithContentType) -> Option<Vec<u8>> {
    let size = stream.Size().ok()?;
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let _ = reader.SetInputStreamOptions(InputStreamOptions::Partial);
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

fn wake_ui(hwnd: HWND) {
    unsafe {
        let _ = PostMessageW(hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
    }
}
