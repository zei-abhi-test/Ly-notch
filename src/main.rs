#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod platform;
mod ui;

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::core::Result;

use crate::core::events::PlatformEvent;
use crate::core::state::{NotchCore, CANVAS_MAX_HEIGHT, CANVAS_MAX_WIDTH, TOP_PADDING};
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
}

impl<'a> NotchAppHandler for AppState<'a> {
    fn on_event(&mut self, event: PlatformEvent) {
        match event {
            PlatformEvent::CursorMoved { x, y } => {
                let snapshot = self.springs.snapshot(self.core.hovered);
                let pill = pill_rect_from_snapshot(&snapshot, CANVAS_MAX_WIDTH, TOP_PADDING);
                let inside = hit_test_pill(x, y, pill);

                self.window.set_click_through(!inside);
                if self.core.set_hovered(inside) {
                    self.springs.set_targets(self.core.target());
                }
            }
            PlatformEvent::TrayReloadRequested => {}
            PlatformEvent::TrayExitRequested => {
                self.core.handle_event(event);
                self.window.close();
            }
        }
    }

    fn on_frame(&mut self, dt: f32) -> bool {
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
    let _com = ComGuard::init()?;

    let core = NotchCore::default();
    let springs = NotchSprings::from_core(&core);
    let spring_params = SpringParams::default();

    let window = NotchWindow::create(CANVAS_MAX_WIDTH as i32, CANVAS_MAX_HEIGHT as i32)?;
    let mut renderer = Renderer::new(
        window.hwnd,
        CANVAS_MAX_WIDTH as u32,
        CANVAS_MAX_HEIGHT as u32,
        &core.theme,
    )?;

    let initial_snapshot = springs.snapshot(core.hovered);
    renderer.render(&initial_snapshot, &core.theme)?;

    let frame_waitable = renderer.frame_waitable();
    let mut app = AppState {
        core,
        springs,
        spring_params,
        renderer,
        window: &window,
    };

    run_event_loop(&window, frame_waitable, &mut app);
    Ok(())
}
