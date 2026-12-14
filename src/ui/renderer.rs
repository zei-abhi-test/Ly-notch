use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_ROUNDED_RECT, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1Image, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_REGULAR,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, IDXGISwapChain2, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICConvertBitmapSource, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::core::{w, Interface, Result};

use crate::core::events::{NotificationPill, PlaybackState};
use crate::core::state::{
    ActivitySnapshot, RgbaColor, ScriptPillSnapshot, ThemeConfig, UiSnapshot, CANVAS_MAX_WIDTH,
    TOP_PADDING, VISUALIZER_BARS,
};
use crate::core::timer::TimerStatus;
use crate::ui::geometry::pill_rect_from_snapshot;
use crate::ui::widgets::activity::status_color;
use crate::ui::widgets::media::media_button_rects;
use crate::ui::widgets::osd::present_system_osd;
use crate::ui::widgets::shelf::{clear_button_rect, shelf_chip_rects};
use crate::ui::widgets::timer::timer_button_rects;

const CAMERA_DOT_COLOR: RgbaColor = RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E);
const MIC_DOT_COLOR: RgbaColor = RgbaColor::from_rgb_u8(0xF9, 0x73, 0x16);

pub struct Renderer {
    _d3d_device: ID3D11Device,
    _d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    d2d_context: ID2D1DeviceContext,
    _dwrite_factory: IDWriteFactory,
    title_format: IDWriteTextFormat,
    subtitle_format: IDWriteTextFormat,
    wic_factory: IWICImagingFactory,
    album_bitmap: Option<ID2D1Bitmap1>,
    last_art_revision: u64,
    swap_chain: IDXGISwapChain1,
    frame_waitable: HANDLE,
    target_bitmap: Option<ID2D1Bitmap1>,
    dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    bg_brush: ID2D1SolidColorBrush,
    border_brush: ID2D1SolidColorBrush,
    accent_brush: ID2D1SolidColorBrush,
    text_brush: ID2D1SolidColorBrush,
    surface_brush: ID2D1SolidColorBrush,
    dot_brush: ID2D1SolidColorBrush,
    width_px: u32,
    height_px: u32,
    dpi: f32,
}

impl Renderer {
    pub fn new(
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        dpi: f32,
        theme: &ThemeConfig,
    ) -> Result<Self> {
        let mut d3d_device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            )?;
        }
        let d3d_device = d3d_device.expect("D3D11CreateDevice returned None");
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;

        let adapter = unsafe { dxgi_device.GetAdapter()? };
        let dxgi_factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };

        let swap_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width_px.max(1),
            Height: height_px.max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
        };

        let swap_chain =
            unsafe { dxgi_factory.CreateSwapChainForComposition(&dxgi_device, &swap_desc, None)? };

        let swap_chain2: IDXGISwapChain2 = swap_chain.cast()?;
        unsafe {
            swap_chain2.SetMaximumFrameLatency(1)?;
        }
        let frame_waitable = unsafe { swap_chain2.GetFrameLatencyWaitableObject() };

        let factory_opts = D2D1_FACTORY_OPTIONS::default();
        let d2d_factory: ID2D1Factory1 = unsafe {
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&factory_opts))?
        };

        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device)? };
        let d2d_context =
            unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)? };

        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let title_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                13.0,
                w!("en-US"),
            )?;
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            fmt
        };
        let subtitle_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.0,
                w!("en-US"),
            )?;
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            fmt
        };

        let wic_factory: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

        let target_bitmap = create_target_bitmap(&d2d_context, &swap_chain, dpi)?;
        unsafe {
            d2d_context.SetTarget(&target_bitmap);
            d2d_context.SetDpi(dpi, dpi);
        }

        let dcomp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device)? };
        let dcomp_target = unsafe { dcomp_device.CreateTargetForHwnd(hwnd, true)? };
        let dcomp_visual = unsafe { dcomp_device.CreateVisual()? };
        unsafe {
            dcomp_visual.SetContent(&swap_chain)?;
            dcomp_target.SetRoot(&dcomp_visual)?;
            dcomp_device.Commit()?;
        }

        let bg_brush = create_brush(&d2d_context, theme.background)?;
        let border_brush = create_brush(&d2d_context, theme.surface)?;
        let accent_brush = create_brush(&d2d_context, theme.accent)?;
        let text_brush = create_brush(&d2d_context, theme.text)?;
        let surface_brush = create_brush(&d2d_context, theme.surface)?;
        let dot_brush = create_brush(&d2d_context, CAMERA_DOT_COLOR)?;

        Ok(Self {
            _d3d_device: d3d_device,
            _d2d_factory: d2d_factory,
            _d2d_device: d2d_device,
            d2d_context,
            _dwrite_factory: dwrite_factory,
            title_format,
            subtitle_format,
            wic_factory,
            album_bitmap: None,
            last_art_revision: 0,
            swap_chain,
            frame_waitable,
            target_bitmap: Some(target_bitmap),
            dcomp_device,
            _dcomp_target: dcomp_target,
            _dcomp_visual: dcomp_visual,
            bg_brush,
            border_brush,
            accent_brush,
            text_brush,
            surface_brush,
            dot_brush,
            width_px,
            height_px,
            dpi,
        })
    }

    pub fn frame_waitable(&self) -> HANDLE {
        self.frame_waitable
    }

    pub fn update_album_art(&mut self, bytes: Option<&[u8]>, revision: u64) {
        if revision == self.last_art_revision {
            return;
        }
        self.last_art_revision = revision;
        self.album_bitmap = bytes.and_then(|raw| decode_wic_bitmap(&self.wic_factory, &self.d2d_context, raw));
    }

    pub fn resize_and_set_dpi(&mut self, width_px: u32, height_px: u32, dpi: f32) -> Result<()> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);

        if width_px == self.width_px && height_px == self.height_px {
            if (dpi - self.dpi).abs() > f32::EPSILON {
                self.dpi = dpi;
                unsafe {
                    self.d2d_context.SetDpi(dpi, dpi);
                }
            }
            return Ok(());
        }

        unsafe {
            self.d2d_context.SetTarget(None::<&ID2D1Image>);
        }
        self.target_bitmap = None;

        unsafe {
            self.swap_chain.ResizeBuffers(
                2,
                width_px,
                height_px,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )?;
        }

        let bitmap = create_target_bitmap(&self.d2d_context, &self.swap_chain, dpi)?;
        unsafe {
            self.d2d_context.SetTarget(&bitmap);
            self.d2d_context.SetDpi(dpi, dpi);
        }

        self.target_bitmap = Some(bitmap);
        self.width_px = width_px;
        self.height_px = height_px;
        self.dpi = dpi;
        Ok(())
    }

    pub fn render(&mut self, snapshot: &UiSnapshot, theme: &ThemeConfig) -> Result<()> {
        let pill = pill_rect_from_snapshot(snapshot, CANVAS_MAX_WIDTH, TOP_PADDING);

        let rounded = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pill.x,
                top: pill.y,
                right: pill.x + pill.width,
                bottom: pill.y + pill.height,
            },
            radiusX: pill.radius,
            radiusY: pill.radius,
        };

        unsafe {
            self.bg_brush.SetColor(&to_d2d_color(theme.background, 0.96));
            self.border_brush.SetColor(&to_d2d_color(theme.surface, 1.0));
            self.accent_brush
                .SetColor(&to_d2d_color(theme.accent, snapshot.content_opacity.max(0.85)));
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.surface_brush
                .SetColor(&to_d2d_color(theme.surface, snapshot.content_opacity.max(0.8)));

            self.d2d_context.BeginDraw();
            self.d2d_context.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            self.d2d_context.FillRoundedRectangle(&rounded, &self.bg_brush);
            self.d2d_context
                .DrawRoundedRectangle(&rounded, &self.border_brush, 1.0, None);

            self.draw_privacy_dots(pill.x, pill.y, pill.width, pill.height, snapshot);

            if !snapshot.hovered && !snapshot.shelf.drag_hovering && snapshot.osd.active && snapshot.content_opacity > 0.01 {
                self.draw_system_osd(pill.x, pill.y, pill.width, pill.height, snapshot, theme);
            } else if (snapshot.hovered || snapshot.shelf.drag_hovering) && snapshot.content_opacity > 0.01 {
                if snapshot.shelf.drag_hovering || !snapshot.shelf.labels.is_empty() {
                    self.draw_expanded_shelf(pill, snapshot, theme);
                } else if let Some(ref activity) = snapshot.activity {
                    self.draw_expanded_activity(pill, activity, snapshot.content_opacity, theme);
                } else if snapshot.has_track || snapshot.playback != PlaybackState::Stopped {
                    self.draw_expanded_media(pill, snapshot, theme);
                } else {
                    self.draw_expanded_timer(pill, snapshot, theme);
                }
            } else if let Some(ref notif) = snapshot.notification {
                if snapshot.content_opacity > 0.01 {
                    self.draw_notification_pill(pill, notif, snapshot.content_opacity, theme);
                }
            } else if let Some(ref activity) = snapshot.activity {
                if snapshot.content_opacity > 0.01 {
                    self.draw_compact_activity(pill, activity, snapshot.content_opacity, theme);
                }
            } else if snapshot.timer.status != TimerStatus::Idle {
                if snapshot.content_opacity > 0.01 {
                    self.draw_compact_timer(pill, snapshot, theme);
                }
            } else if let Some(ref script) = snapshot.script_pill {
                if snapshot.content_opacity > 0.01 {
                    self.draw_script_pill(pill, script, snapshot.content_opacity, theme);
                }
            } else if snapshot.playback == PlaybackState::Playing {
                self.draw_compact_eq(pill.x, pill.y, pill.width, pill.height, snapshot);
            }

            if !snapshot.hovered && !snapshot.shelf.drag_hovering && snapshot.battery.known && snapshot.battery.percent <= 20 {
                self.draw_low_battery_ring(pill.x, pill.y, pill.height, snapshot);
            }

            self.d2d_context.EndDraw(None, None)?;
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;
            self.dcomp_device.Commit()?;
        }

        Ok(())
    }

    unsafe fn draw_privacy_dots(
        &self,
        px: f32,
        py: f32,
        pw: f32,
        ph: f32,
        snapshot: &UiSnapshot,
    ) {
        let mut right = px + pw - 12.0;
        let cy = py + if snapshot.hovered { 16.0 } else { ph * 0.5 };
        if snapshot.privacy.mic_active {
            unsafe {
                self.dot_brush.SetColor(&to_d2d_color(MIC_DOT_COLOR, 1.0));
                let dot = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: right - 6.0,
                        top: cy - 3.0,
                        right,
                        bottom: cy + 3.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                self.d2d_context.FillRoundedRectangle(&dot, &self.dot_brush);
            }
            right -= 10.0;
        }
        if snapshot.privacy.camera_active {
            unsafe {
                self.dot_brush.SetColor(&to_d2d_color(CAMERA_DOT_COLOR, 1.0));
                let dot = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: right - 6.0,
                        top: cy - 3.0,
                        right,
                        bottom: cy + 3.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                self.d2d_context.FillRoundedRectangle(&dot, &self.dot_brush);
            }
        }
    }

    unsafe fn draw_compact_eq(&self, px: f32, py: f32, _pw: f32, ph: f32, snapshot: &UiSnapshot) {
        let base_x = px + 14.0;
        let cy = py + ph * 0.5;
        for (i, &val) in snapshot.bars.iter().take(4).enumerate() {
            let h = (4.0 + val * 14.0).min(18.0);
            let x = base_x + (i as f32) * 4.5;
            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x,
                    top: cy - h * 0.5,
                    right: x + 2.5,
                    bottom: cy + h * 0.5,
                },
                radiusX: 1.25,
                radiusY: 1.25,
            };
            unsafe {
                self.d2d_context.FillRoundedRectangle(&bar, &self.accent_brush);
            }
        }
    }

    unsafe fn draw_system_osd(
        &self,
        px: f32,
        py: f32,
        pw: f32,
        ph: f32,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
    ) {
        let pres = present_system_osd(snapshot.osd.kind, theme);
        let label_w: Vec<u16> = pres.label.encode_utf16().collect();
        let right_limit = if pres.fill_ratio.is_some() {
            px + 86.0
        } else {
            px + pw - 16.0
        };
        let text_rect = D2D_RECT_F {
            left: px + 14.0,
            top: py,
            right: right_limit,
            bottom: py + ph,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &label_w,
                &self.subtitle_format,
                &text_rect,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        if let Some(ratio) = pres.fill_ratio {
            let track_x = px + 90.0;
            let track_w = (pw - 106.0).max(20.0);
            let track_y = py + ph * 0.5 - 3.0;
            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: track_x,
                    top: track_y,
                    right: track_x + track_w,
                    bottom: track_y + 6.0,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&track, &self.surface_brush);
            }

            if ratio > 0.01 {
                let fill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: track_x,
                        top: track_y,
                        right: track_x + track_w * ratio,
                        bottom: track_y + 6.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                unsafe {
                    self.dot_brush
                        .SetColor(&to_d2d_color(pres.accent, snapshot.content_opacity));
                    self.d2d_context.FillRoundedRectangle(&fill, &self.dot_brush);
                }
            }
        }
    }

    unsafe fn draw_low_battery_ring(&self, px: f32, py: f32, ph: f32, snapshot: &UiSnapshot) {
        let cy = py + ph * 0.5;
        let color = if snapshot.battery.charging {
            RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E)
        } else {
            RgbaColor::from_rgb_u8(0xEF, 0x44, 0x44)
        };
        let ring = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: px + 10.0,
                top: cy - 5.0,
                right: px + 20.0,
                bottom: cy + 5.0,
            },
            radiusX: 5.0,
            radiusY: 5.0,
        };
        unsafe {
            self.dot_brush.SetColor(&to_d2d_color(color, 1.0));
            self.d2d_context
                .DrawRoundedRectangle(&ring, &self.dot_brush, 1.8, None);
        }
    }

    unsafe fn draw_expanded_media(
        &self,
        pill: crate::ui::geometry::PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
    ) {
        let art_rect = D2D_RECT_F {
            left: pill.x + 14.0,
            top: pill.y + 14.0,
            right: pill.x + 68.0,
            bottom: pill.y + 68.0,
        };
        if let Some(ref bmp) = self.album_bitmap {
            unsafe {
                self.d2d_context.DrawBitmap(
                    bmp,
                    Some(&art_rect),
                    snapshot.content_opacity,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
        } else {
            let placeholder = D2D1_ROUNDED_RECT {
                rect: art_rect,
                radiusX: 10.0,
                radiusY: 10.0,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&placeholder, &self.surface_brush);
            }
        }

        let title_str = if snapshot.title.is_empty() {
            "LY-NOTCH"
        } else {
            snapshot.title.as_str()
        };
        let artist_str = if snapshot.artist.is_empty() {
            "No active media"
        } else {
            snapshot.artist.as_str()
        };

        let title_w: Vec<u16> = title_str.encode_utf16().collect();
        let artist_w: Vec<u16> = artist_str.encode_utf16().collect();

        let title_rect = D2D_RECT_F {
            left: pill.x + 78.0,
            top: pill.y + 14.0,
            right: pill.x + pill.width - 28.0,
            bottom: pill.y + 34.0,
        };
        let artist_rect = D2D_RECT_F {
            left: pill.x + 78.0,
            top: pill.y + 34.0,
            right: pill.x + pill.width - 28.0,
            bottom: pill.y + 52.0,
        };

        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &title_w,
                &self.title_format,
                &title_rect,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity * 0.65));
            self.d2d_context.DrawText(
                &artist_w,
                &self.subtitle_format,
                &artist_rect,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        let vis_x = pill.x + 78.0;
        let vis_bottom = pill.y + pill.height - 14.0;
        for (i, &val) in snapshot.bars.iter().take(VISUALIZER_BARS).enumerate() {
            let bar_h = 3.0 + val.clamp(0.0, 1.0) * 20.0;
            let bx = vis_x + (i as f32) * 9.5;
            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bx,
                    top: vis_bottom - bar_h,
                    right: bx + 5.5,
                    bottom: vis_bottom,
                },
                radiusX: 2.5,
                radiusY: 2.5,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&bar, &self.accent_brush);
            }
        }

        let btns = media_button_rects(pill);
        let labels = [
            (btns.prev, "<<"),
            (
                btns.play_pause,
                if snapshot.playback == PlaybackState::Playing {
                    "||"
                } else {
                    ">"
                },
            ),
            (btns.next, ">>"),
        ];

        for (r, glyph) in labels {
            let btn_bg = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: r.0,
                    top: r.1,
                    right: r.0 + r.2,
                    bottom: r.1 + r.3,
                },
                radiusX: 6.0,
                radiusY: 6.0,
            };
            let glyph_w: Vec<u16> = glyph.encode_utf16().collect();
            let text_r = D2D_RECT_F {
                left: r.0 + 4.0,
                top: r.1,
                right: r.0 + r.2,
                bottom: r.1 + r.3,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&btn_bg, &self.surface_brush);
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &glyph_w,
                    &self.subtitle_format,
                    &text_r,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }

    unsafe fn draw_compact_activity(
        &self,
        pill: crate::ui::geometry::PillRect,
        act: &ActivitySnapshot,
        opacity: f32,
        theme: &ThemeConfig,
    ) {
        let accent = status_color(act.status, act.accent, theme);
        let cy = pill.y + pill.height * 0.5;
        let dot = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pill.x + 12.0,
                top: cy - 4.0,
                right: pill.x + 20.0,
                bottom: cy + 4.0,
            },
            radiusX: 4.0,
            radiusY: 4.0,
        };
        let label = if act.total_active > 1 {
            format!("{} (+{})", act.title, act.total_active - 1)
        } else {
            act.title.clone()
        };
        let label_w: Vec<u16> = label.encode_utf16().collect();
        let text_r = D2D_RECT_F {
            left: pill.x + 26.0,
            top: pill.y + 4.0,
            right: pill.x + pill.width - 14.0,
            bottom: pill.y + pill.height - 12.0,
        };
        unsafe {
            self.dot_brush.SetColor(&to_d2d_color(accent, opacity));
            self.d2d_context.FillRoundedRectangle(&dot, &self.dot_brush);
            self.text_brush.SetColor(&to_d2d_color(theme.text, opacity));
            self.d2d_context.DrawText(
                &label_w,
                &self.subtitle_format,
                &text_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        if let Some(progress) = act.progress {
            let track_x = pill.x + 14.0;
            let track_w = (pill.width - 28.0).max(12.0);
            let track_y = pill.y + pill.height - 9.0;
            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: track_x,
                    top: track_y,
                    right: track_x + track_w,
                    bottom: track_y + 3.5,
                },
                radiusX: 1.75,
                radiusY: 1.75,
            };
            let fill = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: track_x,
                    top: track_y,
                    right: track_x + track_w * progress.clamp(0.0, 1.0),
                    bottom: track_y + 3.5,
                },
                radiusX: 1.75,
                radiusY: 1.75,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&track, &self.surface_brush);
                self.d2d_context.FillRoundedRectangle(&fill, &self.dot_brush);
            }
        }
    }

    unsafe fn draw_expanded_activity(
        &self,
        pill: crate::ui::geometry::PillRect,
        act: &ActivitySnapshot,
        opacity: f32,
        theme: &ThemeConfig,
    ) {
        let accent = status_color(act.status, act.accent, theme);
        let badge = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pill.x + 16.0,
                top: pill.y + 18.0,
                right: pill.x + 28.0,
                bottom: pill.y + 30.0,
            },
            radiusX: 6.0,
            radiusY: 6.0,
        };
        let header = if act.app.is_empty() {
            act.title.clone()
        } else {
            format!("{} — {}", act.app, act.title)
        };
        let header_w: Vec<u16> = header.encode_utf16().collect();
        let sub_text = if act.total_active > 1 {
            format!("{}  (+{} queued)", act.subtitle, act.total_active - 1)
        } else {
            act.subtitle.clone()
        };
        let sub_w: Vec<u16> = sub_text.encode_utf16().collect();

        let header_r = D2D_RECT_F {
            left: pill.x + 36.0,
            top: pill.y + 14.0,
            right: pill.x + pill.width - 28.0,
            bottom: pill.y + 36.0,
        };
        let sub_r = D2D_RECT_F {
            left: pill.x + 36.0,
            top: pill.y + 38.0,
            right: pill.x + pill.width - 20.0,
            bottom: pill.y + 58.0,
        };

        unsafe {
            self.dot_brush.SetColor(&to_d2d_color(accent, opacity));
            self.d2d_context.FillRoundedRectangle(&badge, &self.dot_brush);
            self.text_brush.SetColor(&to_d2d_color(theme.text, opacity));
            self.d2d_context.DrawText(
                &header_w,
                &self.title_format,
                &header_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, opacity * 0.7));
            self.d2d_context.DrawText(
                &sub_w,
                &self.subtitle_format,
                &sub_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        if let Some(progress) = act.progress {
            let track_x = pill.x + 18.0;
            let track_w = (pill.width - 36.0).max(20.0);
            let track_y = pill.y + pill.height - 18.0;
            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: track_x,
                    top: track_y,
                    right: track_x + track_w,
                    bottom: track_y + 6.0,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            };
            let fill = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: track_x,
                    top: track_y,
                    right: track_x + track_w * progress.clamp(0.0, 1.0),
                    bottom: track_y + 6.0,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&track, &self.surface_brush);
                self.d2d_context.FillRoundedRectangle(&fill, &self.dot_brush);
            }
        }
    }

    unsafe fn draw_script_pill(
        &self,
        pill: crate::ui::geometry::PillRect,
        script: &ScriptPillSnapshot,
        opacity: f32,
        theme: &ThemeConfig,
    ) {
        let dot_color = if script.urgent {
            RgbaColor::from_rgb_u8(0xEF, 0x44, 0x44)
        } else {
            theme.accent
        };
        let cy = pill.y + pill.height * 0.5;
        let dot = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pill.x + 12.0,
                top: cy - 3.5,
                right: pill.x + 19.0,
                bottom: cy + 3.5,
            },
            radiusX: 3.5,
            radiusY: 3.5,
        };
        let label = if script.icon.is_empty() {
            script.text.clone()
        } else {
            format!("[{}] {}", script.icon, script.text)
        };
        let label_w: Vec<u16> = label.encode_utf16().collect();
        let text_r = D2D_RECT_F {
            left: pill.x + 25.0,
            top: pill.y,
            right: pill.x + pill.width - 14.0,
            bottom: pill.y + pill.height,
        };
        unsafe {
            self.dot_brush.SetColor(&to_d2d_color(dot_color, opacity));
            self.d2d_context
                .FillRoundedRectangle(&dot, &self.dot_brush);
            self.text_brush.SetColor(&to_d2d_color(theme.text, opacity));
            self.d2d_context.DrawText(
                &label_w,
                &self.subtitle_format,
                &text_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

        unsafe fn draw_compact_timer(
            &self,
            pill: crate::ui::geometry::PillRect,
            snapshot: &UiSnapshot,
            theme: &ThemeConfig,
        ) {
            let cy = pill.y + pill.height * 0.5;
            let dot = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: pill.x + 12.0,
                    top: cy - 3.5,
                    right: pill.x + 19.0,
                    bottom: cy + 3.5,
                },
                radiusX: 3.5,
                radiusY: 3.5,
            };
            let label = format!("FOCUS {}", snapshot.timer.formatted);
            let label_w: Vec<u16> = label.encode_utf16().collect();
            let text_r = D2D_RECT_F {
                left: pill.x + 25.0,
                top: pill.y,
                right: pill.x + pill.width - 14.0,
                bottom: pill.y + pill.height,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&dot, &self.accent_brush);
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &label_w,
                    &self.subtitle_format,
                    &text_r,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        unsafe fn draw_expanded_timer(
            &self,
            pill: crate::ui::geometry::PillRect,
            snapshot: &UiSnapshot,
            theme: &ThemeConfig,
        ) {
            let title = format!("Focus Timer — {}", snapshot.timer.formatted);
            let title_w: Vec<u16> = title.encode_utf16().collect();
            let title_r = D2D_RECT_F {
                left: pill.x + 18.0,
                top: pill.y + 14.0,
                right: pill.x + pill.width - 28.0,
                bottom: pill.y + 38.0,
            };
            let bat_text = if snapshot.battery.known {
                format!(
                    "Battery {}%{}",
                    snapshot.battery.percent,
                    if snapshot.battery.charging { " (CHG)" } else { "" }
                )
            } else {
                "Drop files here anytime".to_string()
            };
            let bat_w: Vec<u16> = bat_text.encode_utf16().collect();
            let sub_r = D2D_RECT_F {
                left: pill.x + 18.0,
                top: pill.y + 38.0,
                right: pill.x + pill.width - 18.0,
                bottom: pill.y + 56.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &title_w,
                    &self.title_format,
                    &title_r,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity * 0.65));
                self.d2d_context.DrawText(
                    &bat_w,
                    &self.subtitle_format,
                    &sub_r,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            let r = timer_button_rects(pill);
            let toggle_label = if snapshot.timer.status == TimerStatus::Running {
                "Pause"
            } else {
                "Start"
            };
            let btns = [
                (r.toggle, toggle_label),
                (r.reset, "Reset"),
                (r.preset25, "25m"),
                (r.preset5, "5m"),
            ];
            for (rect, text) in btns {
                let bg = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: rect.0,
                        top: rect.1,
                        right: rect.0 + rect.2,
                        bottom: rect.1 + rect.3,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                let w: Vec<u16> = text.encode_utf16().collect();
                let tr = D2D_RECT_F {
                    left: rect.0 + 8.0,
                    top: rect.1,
                    right: rect.0 + rect.2,
                    bottom: rect.1 + rect.3,
                };
                unsafe {
                    self.d2d_context
                        .FillRoundedRectangle(&bg, &self.surface_brush);
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                    self.d2d_context.DrawText(
                        &w,
                        &self.subtitle_format,
                        &tr,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
        }

        unsafe fn draw_expanded_shelf(
            &self,
            pill: crate::ui::geometry::PillRect,
            snapshot: &UiSnapshot,
            theme: &ThemeConfig,
        ) {
            let header = if snapshot.shelf.drag_hovering {
                "Drop files onto LY-NOTCH shelf".to_string()
            } else {
                format!("File Shelf ({}) — drag chips out", snapshot.shelf.labels.len())
            };
            let header_w: Vec<u16> = header.encode_utf16().collect();
            let header_r = D2D_RECT_F {
                left: pill.x + 16.0,
                top: pill.y + 14.0,
                right: pill.x + pill.width - 76.0,
                bottom: pill.y + 36.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &header_w,
                    &self.title_format,
                    &header_r,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            if !snapshot.shelf.labels.is_empty() {
                let clr = clear_button_rect(pill);
                let clr_bg = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: clr.0,
                        top: clr.1,
                        right: clr.0 + clr.2,
                        bottom: clr.1 + clr.3,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                let clr_w: Vec<u16> = "Clear".encode_utf16().collect();
                let clr_r = D2D_RECT_F {
                    left: clr.0 + 10.0,
                    top: clr.1,
                    right: clr.0 + clr.2,
                    bottom: clr.1 + clr.3,
                };
                unsafe {
                    self.d2d_context
                        .FillRoundedRectangle(&clr_bg, &self.surface_brush);
                    self.d2d_context.DrawText(
                        &clr_w,
                        &self.subtitle_format,
                        &clr_r,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                for (label, rect) in snapshot
                    .shelf
                    .labels
                    .iter()
                    .zip(shelf_chip_rects(pill, snapshot.shelf.labels.len()))
                {
                    let chip_bg = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: rect.0,
                            top: rect.1,
                            right: rect.0 + rect.2,
                            bottom: rect.1 + rect.3,
                        },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    let lw: Vec<u16> = label.encode_utf16().collect();
                    let lr = D2D_RECT_F {
                        left: rect.0 + 8.0,
                        top: rect.1,
                        right: rect.0 + rect.2 - 8.0,
                        bottom: rect.1 + rect.3,
                    };
                    unsafe {
                        self.d2d_context
                            .FillRoundedRectangle(&chip_bg, &self.surface_brush);
                        self.d2d_context.DrawText(
                            &lw,
                            &self.subtitle_format,
                            &lr,
                            &self.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            }
        }

        unsafe fn draw_notification_pill(
            &self,
            pill: crate::ui::geometry::PillRect,
            notif: &NotificationPill,
            opacity: f32,
            theme: &ThemeConfig,
        ) {
            let header = format!("{} — {}", notif.app, notif.title);
            let hw: Vec<u16> = header.encode_utf16().collect();
            let bw: Vec<u16> = notif.body.encode_utf16().collect();
            let hr = D2D_RECT_F {
                left: pill.x + 16.0,
                top: pill.y + 8.0,
                right: pill.x + pill.width - 16.0,
                bottom: pill.y + 26.0,
            };
            let br = D2D_RECT_F {
                left: pill.x + 16.0,
                top: pill.y + 26.0,
                right: pill.x + pill.width - 16.0,
                bottom: pill.y + 46.0,
            };
            unsafe {
                self.text_brush.SetColor(&to_d2d_color(theme.text, opacity));
                self.d2d_context.DrawText(
                    &hw,
                    &self.title_format,
                    &hr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, opacity * 0.72));
                self.d2d_context.DrawText(
                    &bw,
                    &self.subtitle_format,
                    &br,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }

impl Drop for Renderer {
    fn drop(&mut self) {
        if !self.frame_waitable.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.frame_waitable);
            }
        }
    }
}

fn decode_wic_bitmap(
    wic: &IWICImagingFactory,
    ctx: &ID2D1DeviceContext,
    raw: &[u8],
) -> Option<ID2D1Bitmap1> {
    unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(raw).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converted = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame).ok()?;
        ctx.CreateBitmapFromWicBitmap(&converted, None).ok()
    }
}

fn create_target_bitmap(
    ctx: &ID2D1DeviceContext,
    swap_chain: &IDXGISwapChain1,
    dpi: f32,
) -> Result<ID2D1Bitmap1> {
    let surface: IDXGISurface = unsafe { swap_chain.GetBuffer(0)? };
    let bitmap_props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        colorContext: ManuallyDrop::new(None),
    };
    unsafe { ctx.CreateBitmapFromDxgiSurface(&surface, Some(&bitmap_props)) }
}

fn create_brush(ctx: &ID2D1DeviceContext, color: RgbaColor) -> Result<ID2D1SolidColorBrush> {
    unsafe { ctx.CreateSolidColorBrush(&to_d2d_color(color, color.a), None) }
}

fn to_d2d_color(color: RgbaColor, alpha_override: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a * alpha_override,
    }
}
