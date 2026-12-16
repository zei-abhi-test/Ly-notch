use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, ManuallyDrop};
use std::time::Instant;

use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_BRUSH_PROPERTIES, D2D1_DASH_STYLE_DASH,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_MAP_OPTIONS_READ, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE, ID2D1Bitmap, ID2D1Bitmap1,
    ID2D1Device, ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1, ID2D1Geometry, ID2D1Image,
    ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, ID3D11Device,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteInlineObject, IDWriteTextFormat,
    IDWriteTypography, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE,
    DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICConvertBitmapSource, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
use windows::core::{w, Interface, Result};

use crate::core::calendar::build_month_cells;
use crate::core::events::{CardKind, NotificationPill, PlaybackState, UiAction, WeatherIcon};
use crate::core::state::{
    ActivitySnapshot, RgbaColor, ScriptPillSnapshot, SecondaryBubbleSnapshot, ShelfItemPreview,
    SystemOsdKind, ThemeConfig, TransientAlert, UiSnapshot, CANVAS_WIDTH, COMPACT_PILL_HEIGHT,
    EXPANDED_PANEL_HEIGHT, IDLE_PILL_HEIGHT, TOP_PADDING, VISUALIZER_BARS,
};
use crate::core::sysmon::format_rate_kbps;
use crate::core::timer::{TimerMode, TimerStatus};
use crate::core::todo::{item_due_badge, DueUrgency};
use crate::platform::icons::{
    extract_file_icon_bgra, extract_shell_icon_bgra, resolve_media_app_exe, ExtractedIcon,
};
use crate::ui::geometry::{bubble_rect_from_snapshot, pill_rect_from_snapshot, PillRect};
use crate::ui::hit_test::{ControlId, CursorKind, HitRegion, HitRegistry, RectF, ScrollTarget};
use crate::ui::icons::{draw_vector_icon, VectorIcon};
use crate::ui::widgets::activity::status_color;
use crate::ui::widgets::audio::{format_audio_device_chips, AudioDeviceGlyph};
use crate::ui::widgets::dashboard::{compute_bento_layout, short_source_badge};
use crate::ui::widgets::links::{browser_accent_color, domain_subtitle, short_browser_tag};
use crate::ui::widgets::osd::present_system_osd;
use crate::ui::widgets::shelf::shelf_badge_color;
use crate::ui::widgets::sysmon::catmull_rom_bezier_pair;

const CAMERA_DOT_COLOR: RgbaColor = RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E);
const MIC_DOT_COLOR: RgbaColor = RgbaColor::from_rgb_u8(0xF9, 0x73, 0x16);
const TRACK_TRANSITION_SECS: f32 = 0.32;

#[derive(Clone, Copy)]
enum TransportGlyph {
    Previous,
    Play,
    Pause,
    Next,
}

struct LayeredSurface {
    target_bitmap: ID2D1Bitmap1,
    staging_bitmap: ID2D1Bitmap1,
    mem_dc: HDC,
    dib_bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    dib_bits: *mut u8,
    width_px: u32,
    height_px: u32,
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.old_obj.is_invalid() {
                    let _ = SelectObject(self.mem_dc, self.old_obj);
                }
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.dib_bitmap.is_invalid() {
                let _ = DeleteObject(self.dib_bitmap);
            }
        }
    }
}

pub struct Renderer {
    hwnd: HWND,
    _d3d_device: ID3D11Device,
    d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    d2d_context: ID2D1DeviceContext,
    _dwrite_factory: IDWriteFactory,
    title_format: IDWriteTextFormat,
    subtitle_format: IDWriteTextFormat,
    center_format: IDWriteTextFormat,
    small_center_format: IDWriteTextFormat,
    large_format: IDWriteTextFormat,
    timer_format: IDWriteTextFormat,
    timer_typography: Option<IDWriteTypography>,
    wic_factory: IWICImagingFactory,
    album_bitmap: Option<ID2D1Bitmap1>,
    album_accent: Option<RgbaColor>,
    last_art_revision: u64,
    prev_bitmap: Option<ID2D1Bitmap1>,
    prev_title: String,
    prev_artist: String,
    prev_accent: Option<RgbaColor>,
    cur_title: String,
    cur_artist: String,
    track_transition_start: Option<Instant>,
    dashed_stroke: Option<ID2D1StrokeStyle>,
    shelf_thumbs: Vec<(u64, ID2D1Bitmap1)>,
    icon_cache: HashMap<String, Option<ID2D1Bitmap1>>,
    surface: Option<LayeredSurface>,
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
        let hw_res = unsafe {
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
            )
        };
        if hw_res.is_err() {
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                )?;
            }
        }
        let d3d_device = d3d_device.expect("D3D11CreateDevice returned None");
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;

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
            configure_ellipsis_trimming(&dwrite_factory, &fmt);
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
            configure_ellipsis_trimming(&dwrite_factory, &fmt);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            fmt
        };
        let center_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.0,
                w!("en-US"),
            )?;
            configure_ellipsis_trimming(&dwrite_factory, &fmt);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            fmt
        };
        let small_center_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                9.5,
                w!("en-US"),
            )?;
            configure_ellipsis_trimming(&dwrite_factory, &fmt);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            fmt
        };
        let large_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                22.0,
                w!("en-US"),
            )?;
            configure_ellipsis_trimming(&dwrite_factory, &fmt);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            fmt
        };
        let timer_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                22.0,
                w!("en-US"),
            )?;
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            fmt
        };
        let timer_typography = unsafe {
            dwrite_factory.CreateTypography().ok().and_then(|typo| {
                let feat = DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                };
                if typo.AddFontFeature(feat).is_ok() {
                    Some(typo)
                } else {
                    None
                }
            })
        };

        let wic_factory: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

        let surface = create_layered_surface(&d2d_context, width_px, height_px, dpi)?;
        unsafe {
            d2d_context.SetTarget(&surface.target_bitmap);
            d2d_context.SetDpi(dpi, dpi);
        }

        let bg_brush = create_brush(&d2d_context, theme.background)?;
        let border_brush = create_brush(&d2d_context, theme.surface)?;
        let accent_brush = create_brush(&d2d_context, theme.accent)?;
        let text_brush = create_brush(&d2d_context, theme.text)?;
        let surface_brush = create_brush(&d2d_context, theme.surface)?;
        let dot_brush = create_brush(&d2d_context, CAMERA_DOT_COLOR)?;
        let dash_props = D2D1_STROKE_STYLE_PROPERTIES {
            dashStyle: D2D1_DASH_STYLE_DASH,
            ..Default::default()
        };
        let d2d_base_factory: ID2D1Factory = d2d_factory.cast()?;
        let dashed_stroke = unsafe { d2d_base_factory.CreateStrokeStyle(&dash_props, None).ok() };

        Ok(Self {
            hwnd,
            _d3d_device: d3d_device,
            d2d_factory,
            _d2d_device: d2d_device,
            d2d_context,
            _dwrite_factory: dwrite_factory,
            title_format,
            subtitle_format,
            center_format,
            small_center_format,
            large_format,
            timer_format,
            timer_typography,
            wic_factory,
            album_bitmap: None,
            album_accent: None,
            last_art_revision: 0,
            prev_bitmap: None,
            prev_title: String::new(),
            prev_artist: String::new(),
            prev_accent: None,
            cur_title: String::new(),
            cur_artist: String::new(),
            track_transition_start: None,
            dashed_stroke,
            shelf_thumbs: Vec::new(),
            icon_cache: HashMap::new(),
            surface: Some(surface),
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

    pub fn has_active_transitions(&self) -> bool {
        self.track_transition_start
            .is_some_and(|t| t.elapsed().as_secs_f32() < TRACK_TRANSITION_SECS)
    }

    fn track_transition_t(&self) -> f32 {
        match self.track_transition_start {
            Some(start) => (start.elapsed().as_secs_f32() / TRACK_TRANSITION_SECS).clamp(0.0, 1.0),
            None => 1.0,
        }
    }

    fn lerped_media_accent(&self, theme: &ThemeConfig) -> RgbaColor {
        let target = self.album_accent.unwrap_or(theme.accent);
        let t = self.track_transition_t();
        if t < 1.0 {
            let from = self.prev_accent.unwrap_or(theme.accent);
            lerp_color(from, target, t)
        } else {
            target
        }
    }

    pub fn update_media_visuals(
        &mut self,
        title: &str,
        artist: &str,
        bytes: Option<&[u8]>,
        revision: u64,
    ) {
        if revision == self.last_art_revision && self.cur_title == title && self.cur_artist == artist
        {
            return;
        }
        let had_prev = !self.cur_title.is_empty() || self.album_bitmap.is_some();
        if had_prev {
            self.prev_bitmap = self.album_bitmap.take();
            self.prev_title = self.cur_title.clone();
            self.prev_artist = self.cur_artist.clone();
            self.prev_accent = self.album_accent;
            self.track_transition_start = Some(Instant::now());
        } else {
            self.prev_bitmap = None;
            self.track_transition_start = None;
        }

        self.cur_title = title.to_string();
        self.cur_artist = artist.to_string();

        if revision != self.last_art_revision {
            self.last_art_revision = revision;
            match bytes.and_then(|raw| {
                decode_wic_bitmap_and_accent(&self.wic_factory, &self.d2d_context, raw)
            }) {
                Some((bmp, accent)) => {
                    self.album_bitmap = Some(bmp);
                    self.album_accent = accent;
                }
                None => {
                    self.album_bitmap = None;
                    self.album_accent = None;
                }
            }
        }
    }

    fn sync_shelf_thumbs(&mut self, items: &[ShelfItemPreview]) {
        self.shelf_thumbs
            .retain(|(id, _)| items.iter().any(|it| it.id == *id && it.bmp_bytes.is_some()));
        for item in items.iter().take(6) {
            if let Some(ref raw) = item.bmp_bytes {
                if !self.shelf_thumbs.iter().any(|(id, _)| *id == item.id) {
                    if let Some((bmp, _)) =
                        decode_wic_bitmap_and_accent(&self.wic_factory, &self.d2d_context, raw)
                    {
                        self.shelf_thumbs.push((item.id, bmp));
                    }
                }
            }
        }
    }

    fn cache_extracted_icon(&mut self, key: String, extracted: Option<ExtractedIcon>) {
        let bmp = extracted
            .and_then(|ic| create_d2d_bitmap_from_bgra(&self.d2d_context, ic.width, ic.height, &ic.bgra));
        self.icon_cache.insert(key, bmp);
    }

    fn sync_cached_icons(&mut self, snapshot: &UiSnapshot) {
        if self.icon_cache.len() > 96 {
            self.icon_cache.clear();
        }
        for link in snapshot.links.iter().take(6) {
            if !link.browser_exe.is_empty() {
                let key = format!("exe:{}", link.browser_exe);
                if !self.icon_cache.contains_key(&key) {
                    let extracted = extract_shell_icon_bgra(&self.wic_factory, &link.browser_exe, false);
                    self.cache_extracted_icon(key, extracted);
                }
            }
        }
        for item in snapshot.shelf.items.iter().take(6) {
            if item.is_file {
                if let Some(ref p) = item.file_path {
                    let key = format!("file:{}", p.to_string_lossy());
                    if !self.icon_cache.contains_key(&key) {
                        let extracted = extract_file_icon_bgra(&self.wic_factory, p);
                        self.cache_extracted_icon(key, extracted);
                    }
                }
            }
        }
        if !snapshot.media_source_app.is_empty() {
            let key = format!("media:{}", snapshot.media_source_app);
            if !self.icon_cache.contains_key(&key) {
                let extracted = resolve_media_app_exe(&snapshot.media_source_app)
                    .and_then(|exe| extract_shell_icon_bgra(&self.wic_factory, &exe, false));
                self.cache_extracted_icon(key, extracted);
            }
        }
        for s in snapshot.audio_sessions.iter().take(12) {
            if !s.exe_path.is_empty() {
                let key = format!("exe:{}", s.exe_path);
                if !self.icon_cache.contains_key(&key) {
                    let extracted = extract_shell_icon_bgra(&self.wic_factory, &s.exe_path, false);
                    self.cache_extracted_icon(key, extracted);
                }
            }
        }
        if let Some(TransientAlert::Notification(ref notif)) = snapshot.active_alert {
            let key = format!("notif:{}", notif.id);
            if !self.icon_cache.contains_key(&key) {
                let bmp = notif
                    .icon_bytes
                    .as_deref()
                    .and_then(|raw| decode_wic_bitmap_and_accent(&self.wic_factory, &self.d2d_context, raw))
                    .map(|(bmp, _)| bmp);
                self.icon_cache.insert(key, bmp);
            }
        }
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
        self.surface = None;

        let new_surface = create_layered_surface(&self.d2d_context, width_px, height_px, dpi)?;
        unsafe {
            self.d2d_context.SetTarget(&new_surface.target_bitmap);
            self.d2d_context.SetDpi(dpi, dpi);
        }

        self.surface = Some(new_surface);
        self.width_px = width_px;
        self.height_px = height_px;
        self.dpi = dpi;
        Ok(())
    }

    pub fn render(
        &mut self,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) -> Result<()> {
        hits.clear();
        self.sync_shelf_thumbs(&snapshot.shelf.items);
        self.sync_cached_icons(snapshot);
        if self
            .track_transition_start
            .is_some_and(|t| t.elapsed().as_secs_f32() >= TRACK_TRANSITION_SECS)
        {
            self.track_transition_start = None;
            self.prev_bitmap = None;
        }

        let compact_h = if snapshot.active_alert.is_some() {
            match snapshot.active_alert {
                Some(TransientAlert::Notification(_) | TransientAlert::TodoDue { .. }) => 56.0,
                Some(TransientAlert::DeviceBanner { .. }) => 44.0,
                Some(TransientAlert::PrivacyBanner { .. }) => 42.0,
                Some(TransientAlert::SystemOsd(_)) => 38.0,
                None => IDLE_PILL_HEIGHT,
            }
        } else if snapshot.timer.alert_active {
            44.0
        } else if snapshot.primary_compact.is_some() {
            COMPACT_PILL_HEIGHT
        } else {
            IDLE_PILL_HEIGHT
        };
        let target_exp_h = EXPANDED_PANEL_HEIGHT;

        let mut pill = pill_rect_from_snapshot(snapshot, CANVAS_WIDTH, TOP_PADDING);
        if (pill.height - compact_h).abs() < 0.05 || (pill.height - target_exp_h).abs() < 0.05 {
            pill.x = pill.x.round();
            pill.y = pill.y.round();
            pill.width = pill.width.round();
            pill.height = pill.height.round();
        }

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

        let border_color = if snapshot.timer.alert_active {
            theme.accent
        } else {
            theme.border
        };
        let border_width = if snapshot.timer.alert_active { 1.8 } else { 1.0 };

        let expand_t = ((pill.height - compact_h) / (target_exp_h - compact_h).max(1.0)).clamp(0.0, 1.0);
        let compact_alpha =
            (1.0 - (expand_t / 0.35).clamp(0.0, 1.0)) * snapshot.content_opacity.max(0.85);
        let expanded_alpha =
            ((expand_t - 0.35) / 0.55).clamp(0.0, 1.0) * snapshot.content_opacity;
        let interactive_expanded = expand_t > 0.75;
        let hero_cover_morph = expand_t > 0.02
            && expand_t < 0.98
            && matches!(snapshot.active_card, CardKind::Media | CardKind::Dashboard)
            && snapshot.primary_compact == Some(CardKind::Media)
            && !snapshot.shelf.drag_hovering
            && !snapshot.timer.alert_active
            && snapshot.active_alert.is_none();

        unsafe {
            self.bg_brush.SetColor(&to_d2d_color(theme.background, 0.96));
            self.border_brush.SetColor(&to_d2d_color(border_color, 1.0));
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

            let pill_geom: Option<ID2D1Geometry> = self
                .d2d_factory
                .CreateRoundedRectangleGeometry(&rounded)
                .ok()
                .map(|g| g.into());
            let mut pushed_layer = false;
            let mut layer_params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: rounded.rect,
                geometricMask: ManuallyDrop::new(pill_geom),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            if layer_params.geometricMask.is_some() {
                self.d2d_context.PushLayer(&layer_params, None);
                pushed_layer = true;
            }

            self.draw_privacy_dots(pill.x, pill.y, pill.width, pill.height, snapshot, hits);

            if !snapshot.hovered && !snapshot.shelf.drag_hovering {
                if compact_alpha > 0.01 {
                    let mut c_snap = snapshot.clone();
                    c_snap.content_opacity = compact_alpha;
                    self.accent_brush
                        .SetColor(&to_d2d_color(theme.accent, compact_alpha));
                    self.surface_brush
                        .SetColor(&to_d2d_color(theme.surface, compact_alpha));
                    if c_snap.timer.alert_active {
                        self.draw_timer_alert_banner(pill, &c_snap, theme, hits);
                    } else if let Some(ref alert) = c_snap.active_alert {
                        self.draw_transient_alert(pill, alert, &c_snap, compact_alpha, theme, hits);
                    } else {
                        self.draw_compact_primary(pill, &c_snap, theme);
                    }
                    if c_snap.battery.known && c_snap.battery.percent <= 20 {
                        self.draw_low_battery_ring(pill.x, pill.y, pill.height, &c_snap);
                    }
                } else if expanded_alpha > 0.01 {
                    let mut e_snap = snapshot.clone();
                    e_snap.content_opacity = expanded_alpha;
                    hits.set_recording(false);
                    self.draw_expanded_contents(pill, &e_snap, theme, hits);
                    hits.set_recording(true);
                }
            } else {
                if compact_alpha > 0.01 && !snapshot.shelf.drag_hovering {
                    let mut c_snap = snapshot.clone();
                    c_snap.content_opacity = compact_alpha;
                    self.accent_brush
                        .SetColor(&to_d2d_color(theme.accent, compact_alpha));
                    self.surface_brush
                        .SetColor(&to_d2d_color(theme.surface, compact_alpha));
                    if c_snap.timer.alert_active {
                        hits.set_recording(false);
                        self.draw_timer_alert_banner(pill, &c_snap, theme, hits);
                        hits.set_recording(true);
                    } else if let Some(ref alert) = c_snap.active_alert {
                        hits.set_recording(false);
                        self.draw_transient_alert(pill, alert, &c_snap, compact_alpha, theme, hits);
                        hits.set_recording(true);
                    } else {
                        self.draw_compact_primary(pill, &c_snap, theme);
                    }
                }
                if expanded_alpha > 0.01 {
                    let mut e_snap = snapshot.clone();
                    e_snap.content_opacity = expanded_alpha;
                    self.accent_brush
                        .SetColor(&to_d2d_color(theme.accent, expanded_alpha.max(0.1)));
                    self.surface_brush
                        .SetColor(&to_d2d_color(theme.surface, expanded_alpha.max(0.1)));
                    hits.set_recording(interactive_expanded);
                    self.draw_expanded_contents(pill, &e_snap, theme, hits);
                    hits.set_recording(true);
                }
            }

            if hero_cover_morph {
                let (target_x, target_y, target_sz) = if snapshot.active_card == CardKind::Dashboard {
                    let bento = compute_bento_layout(pill, 34.0);
                    (bento.top_left.x + 12.0, bento.top_left.y + 12.0, 58.0)
                } else {
                    (pill.x + 14.0, pill.y + 34.0, 60.0)
                };
                let start_cy = pill.y + compact_h * 0.5;
                let hx = lerp(pill.x + 8.0, target_x, expand_t);
                let hy = lerp(start_cy - 12.0, target_y, expand_t);
                let hsz = lerp(24.0, target_sz, expand_t);
                let hr = lerp(6.0, 12.0, expand_t);
                self.draw_media_cover(
                    RectF::new(hx, hy, hsz, hsz),
                    hr,
                    snapshot.content_opacity.max(0.92),
                    theme,
                );
            }

            if pushed_layer {
                self.d2d_context.PopLayer();
            }
            ManuallyDrop::drop(&mut layer_params.geometricMask);
            ManuallyDrop::drop(&mut layer_params.opacityBrush);

            self.d2d_context
                .DrawRoundedRectangle(&rounded, &self.border_brush, border_width, None);

            if let (Some(bubble_rect), Some(sec)) = (
                bubble_rect_from_snapshot(snapshot, CANVAS_WIDTH, TOP_PADDING),
                snapshot.secondary_bubble.as_ref(),
            ) {
                self.draw_detached_bubble(
                    bubble_rect,
                    sec,
                    snapshot.bubble_opacity,
                    theme,
                    hits,
                );
            }

            self.d2d_context.EndDraw(None, None)?;
            self.present_layered()?;
        }

        Ok(())
    }

    fn present_layered(&self) -> Result<()> {
        let Some(ref surface) = self.surface else {
            return Ok(());
        };
        unsafe {
            surface
                .staging_bitmap
                .CopyFromBitmap(None, &surface.target_bitmap, None)?;
            let mapped = surface.staging_bitmap.Map(D2D1_MAP_OPTIONS_READ)?;
            let row_bytes = (surface.width_px * 4) as usize;
            let src_pitch = mapped.pitch as usize;
            for row in 0..(surface.height_px as usize) {
                std::ptr::copy_nonoverlapping(
                    mapped.bits.add(row * src_pitch),
                    surface.dib_bits.add(row * row_bytes),
                    row_bytes,
                );
            }
            let unmap_res = surface.staging_bitmap.Unmap();
            unmap_res?;

            let sz = SIZE {
                cx: surface.width_px as i32,
                cy: surface.height_px as i32,
            };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                HDC::default(),
                None,
                Some(&sz),
                surface.mem_dc,
                Some(&src_pt),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
        }
        Ok(())
    }

    unsafe fn draw_expanded_contents(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        unsafe {
            self.draw_card_tabs(pill, snapshot, theme, hits);
            match snapshot.active_card {
                CardKind::Dashboard => self.draw_expanded_dashboard(pill, snapshot, theme, hits),
                CardKind::Shelf => self.draw_expanded_shelf(pill, snapshot, theme, hits),
                CardKind::Activity => {
                    if let Some(ref activity) = snapshot.activity {
                        self.draw_expanded_activity(
                            pill,
                            activity,
                            snapshot.content_opacity,
                            theme,
                            hits,
                        );
                    } else {
                        self.draw_expanded_timer(pill, snapshot, theme, hits);
                    }
                }
                CardKind::Media => self.draw_expanded_media(pill, snapshot, theme, hits),
                CardKind::Timer => self.draw_expanded_timer(pill, snapshot, theme, hits),
                CardKind::Audio => self.draw_expanded_audio(pill, snapshot, theme, hits),
                CardKind::SysMon => self.draw_expanded_sysmon(pill, snapshot, theme),
                CardKind::Links => self.draw_expanded_links(pill, snapshot, theme, hits),
            }
        }
    }

    unsafe fn draw_button(
        &self,
        id: ControlId,
        rect: RectF,
        radius: f32,
        label: &str,
        active_highlight: bool,
        opacity: f32,
        theme: &ThemeConfig,
        action: UiAction,
        draggable: bool,
        hits: &mut HitRegistry,
    ) {
        unsafe {
            self.draw_button_with_icon(
                id,
                rect,
                radius,
                None,
                label,
                active_highlight,
                opacity,
                theme,
                action,
                draggable,
                hits,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_button_with_icon(
        &self,
        id: ControlId,
        rect: RectF,
        radius: f32,
        icon: Option<VectorIcon>,
        label: &str,
        active_highlight: bool,
        opacity: f32,
        theme: &ThemeConfig,
        action: UiAction,
        draggable: bool,
        hits: &mut HitRegistry,
    ) {
        let is_pressed = hits.pressed == Some(id);
        let is_hovered = hits.hovered == Some(id);

        let base = if active_highlight || is_pressed {
            theme.accent
        } else if is_hovered {
            RgbaColor {
                r: (theme.surface.r + 0.14).min(1.0),
                g: (theme.surface.g + 0.14).min(1.0),
                b: (theme.surface.b + 0.16).min(1.0),
                a: theme.surface.a,
            }
        } else {
            theme.surface
        };

        let fill_alpha = if is_pressed {
            opacity
        } else if is_hovered {
            opacity * 0.95
        } else if active_highlight {
            opacity * 0.85
        } else {
            opacity * 0.9
        };

        let text_color = if active_highlight || is_pressed {
            theme.background
        } else {
            theme.text
        };

        let bg = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x,
                top: rect.y,
                right: rect.x + rect.width,
                bottom: rect.y + rect.height,
            },
            radiusX: radius,
            radiusY: radius,
        };
        let text_left_pad = if icon.is_some() { 20.0 } else if rect.width > 14.0 { 4.0 } else { 1.0 };
        let text_right_pad = if rect.width > 14.0 { 4.0 } else { 1.0 };
        let clip_rect = D2D_RECT_F {
            left: rect.x + text_left_pad,
            top: rect.y,
            right: (rect.x + rect.width - text_right_pad).max(rect.x + text_left_pad + 1.0),
            bottom: rect.y + rect.height,
        };
        let label_w: Vec<u16> = label.encode_utf16().collect();

        unsafe {
            self.dot_brush.SetColor(&to_d2d_color(base, fill_alpha));
            self.d2d_context.FillRoundedRectangle(&bg, &self.dot_brush);
            if let Some(ico) = icon {
                self.text_brush.SetColor(&to_d2d_color(text_color, opacity));
                draw_vector_icon(
                    &self.d2d_context,
                    &self.text_brush,
                    ico,
                    rect.x + 11.0,
                    rect.y + rect.height * 0.5,
                    11.0,
                );
            }
            self.d2d_context
                .PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            self.text_brush.SetColor(&to_d2d_color(text_color, opacity));
            self.d2d_context.DrawText(
                &label_w,
                &self.center_format,
                &clip_rect,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.d2d_context.PopAxisAlignedClip();
        }

        hits.push(HitRegion {
            id,
            rect,
            cursor: CursorKind::Pointer,
            action,
            draggable,
            slider: false,
        });
    }

    unsafe fn draw_card_tabs(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let mut x = pill.x + 14.0;
        let y = pill.y + 10.0;
        let max_right = pill.x + pill.width - 32.0;
        for &card in &snapshot.available_cards {
            let (label, w) = match card {
                CardKind::Dashboard => ("Dashboard", 82.0),
                CardKind::Media => ("Media", 58.0),
                CardKind::Timer => ("Timer", 58.0),
                CardKind::Audio => ("Audio", 58.0),
                CardKind::SysMon => ("Stats", 56.0),
                CardKind::Links => ("Links", 56.0),
                CardKind::Activity => ("Live", 50.0),
                CardKind::Shelf => ("Shelf", 56.0),
            };
            if x + w > max_right {
                break;
            }
            let rect = RectF::new(x, y, w, 18.0);
            let active = snapshot.active_card == card;
            unsafe {
                self.draw_button_with_icon(
                    ControlId::CardTab(card),
                    rect,
                    9.0,
                    Some(VectorIcon::from(card)),
                    label,
                    active,
                    snapshot.content_opacity,
                    theme,
                    UiAction::SelectCard(card),
                    false,
                    hits,
                );
            }
            x += w + 4.0;
        }
    }

    unsafe fn draw_privacy_dots(
        &self,
        px: f32,
        py: f32,
        pw: f32,
        ph: f32,
        snapshot: &UiSnapshot,
        hits: &mut HitRegistry,
    ) {
        let mut right = px + pw - 12.0;
        let cy = py + if snapshot.hovered { 18.0 } else { ph * 0.5 };
        if snapshot.privacy.mic_active {
            let dot_rect = RectF::new(right - 8.0, cy - 5.0, 10.0, 10.0);
            let mic_color = if snapshot.privacy.mic_muted {
                RgbaColor::from_rgb_u8(0xEF, 0x44, 0x44)
            } else {
                MIC_DOT_COLOR
            };
            unsafe {
                self.dot_brush.SetColor(&to_d2d_color(mic_color, 1.0));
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
                if snapshot.privacy.mic_muted {
                    self.d2d_context
                        .DrawRoundedRectangle(&dot, &self.dot_brush, 1.4, None);
                } else {
                    self.d2d_context.FillRoundedRectangle(&dot, &self.dot_brush);
                }
            }
            if snapshot.hovered {
                hits.push(HitRegion {
                    id: ControlId::MicPrivacyDot,
                    rect: dot_rect,
                    cursor: CursorKind::Pointer,
                    action: UiAction::MicMuteToggle,
                    draggable: false,
                    slider: false,
                });
            }
            right -= 12.0;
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

    unsafe fn draw_compact_primary(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
    ) {
        match snapshot.primary_compact {
            Some(CardKind::Activity) => {
                if let Some(ref activity) = snapshot.activity {
                    if snapshot.content_opacity > 0.01 {
                        unsafe {
                            self.draw_compact_activity(
                                pill,
                                activity,
                                snapshot.content_opacity,
                                theme,
                            );
                        }
                    }
                }
            }
            Some(CardKind::Timer) => {
                if snapshot.content_opacity > 0.01 {
                    unsafe {
                        self.draw_compact_timer(pill, snapshot, theme);
                    }
                }
            }
            Some(CardKind::Media | CardKind::Dashboard) => {
                unsafe {
                    self.draw_compact_media(pill, snapshot, theme);
                }
            }
            Some(CardKind::Shelf) => {
                let label = format!("Shelf ({})", snapshot.shelf.items.len());
                let label_w: Vec<u16> = label.encode_utf16().collect();
                let r = D2D_RECT_F {
                    left: pill.x + 14.0,
                    top: pill.y,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + pill.height,
                };
                unsafe {
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                    self.d2d_context.DrawText(
                        &label_w,
                        &self.subtitle_format,
                        &r,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            Some(CardKind::Audio) => {
                let label = if snapshot.volume_muted {
                    "VOL MUTED".to_string()
                } else {
                    format!("VOL {}%", (snapshot.volume_level * 100.0).round() as u32)
                };
                let label_w: Vec<u16> = label.encode_utf16().collect();
                let r = D2D_RECT_F {
                    left: pill.x + 14.0,
                    top: pill.y,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + pill.height,
                };
                unsafe {
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                    self.d2d_context.DrawText(
                        &label_w,
                        &self.subtitle_format,
                        &r,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            Some(CardKind::SysMon) => {
                let label = format!("CPU {:.0}%  MEM {:.0}%", snapshot.sysmon.latest.cpu_pct, snapshot.sysmon.latest.mem_pct);
                let label_w: Vec<u16> = label.encode_utf16().collect();
                let r = D2D_RECT_F {
                    left: pill.x + 14.0,
                    top: pill.y,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + pill.height,
                };
                unsafe {
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                    self.d2d_context.DrawText(
                        &label_w,
                        &self.subtitle_format,
                        &r,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            Some(CardKind::Links) => {
                let label = format!("Links ({})", snapshot.links.len());
                let label_w: Vec<u16> = label.encode_utf16().collect();
                let r = D2D_RECT_F {
                    left: pill.x + 14.0,
                    top: pill.y,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + pill.height,
                };
                unsafe {
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                    self.d2d_context.DrawText(
                        &label_w,
                        &self.subtitle_format,
                        &r,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            None => {
                if let Some(ref script) = snapshot.script_pill {
                    if snapshot.content_opacity > 0.01 {
                        unsafe {
                            self.draw_script_pill(pill, script, snapshot.content_opacity, theme);
                        }
                    }
                }
            }
        }
    }

    unsafe fn draw_compact_media(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
    ) {
        let cy = pill.y + pill.height * 0.5;
        let art_sz = (pill.height - 8.0).clamp(20.0, 26.0);
        let art_rect = RectF::new(pill.x + 8.0, cy - art_sz * 0.5, art_sz, art_sz);
        unsafe {
            self.draw_media_cover(art_rect, 6.0, snapshot.content_opacity.max(0.92), theme);
        }

        let privacy_pad = if snapshot.privacy.camera_active || snapshot.privacy.mic_active {
            28.0
        } else {
            12.0
        };

        if snapshot.playback == PlaybackState::Playing {
            // 12 slim vertical rounded waveform bars tinted by dominant album accent centered smoothly.
            let vis_color = self.lerped_media_accent(theme);
            let bar_count = 12usize;
            let bar_w = 2.6_f32;
            let pitch = 5.4_f32;
            let total_vis_w = (bar_count as f32 - 1.0) * pitch + bar_w;
            let zone_left = art_rect.x + art_rect.width + 10.0;
            let zone_right = pill.x + pill.width - privacy_pad;
            let base_x = zone_left + ((zone_right - zone_left) - total_vis_w).max(0.0) * 0.5;

            for i in 0..bar_count {
                let b_idx = (i * VISUALIZER_BARS / bar_count).min(VISUALIZER_BARS - 1);
                let val = snapshot.bars[b_idx];
                let h = (3.5 + val * 15.5).min(pill.height - 8.0);
                let x = base_x + (i as f32) * pitch;
                let bar = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: x,
                        top: cy - h * 0.5,
                        right: x + bar_w,
                        bottom: cy + h * 0.5,
                    },
                    radiusX: 1.3,
                    radiusY: 1.3,
                };
                unsafe {
                    self.dot_brush
                        .SetColor(&to_d2d_color(vis_color, snapshot.content_opacity.max(0.9)));
                    self.d2d_context
                        .FillRoundedRectangle(&bar, &self.dot_brush);
                }
            }
            return;
        }

        let tt = self.track_transition_t();
        let text_left = art_rect.x + art_rect.width + 8.0;
        let text_right = (pill.x + pill.width - privacy_pad).max(text_left + 16.0);
        if tt < 1.0 && !self.prev_title.is_empty() {
            let prev_alpha = (1.0 - tt) * snapshot.content_opacity.max(0.9);
            let pw: Vec<u16> = self.prev_title.encode_utf16().collect();
            let pr = D2D_RECT_F {
                left: text_left,
                top: pill.y - tt * 4.0,
                right: text_right,
                bottom: pill.y + pill.height - tt * 4.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, prev_alpha));
                self.d2d_context.DrawText(
                    &pw,
                    &self.subtitle_format,
                    &pr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        let title = if snapshot.title.is_empty() {
            "Media"
        } else {
            snapshot.title.as_str()
        };
        let title_w: Vec<u16> = title.encode_utf16().collect();
        let in_alpha = if tt < 1.0 { tt } else { 1.0 } * snapshot.content_opacity.max(0.9);
        let text_r = D2D_RECT_F {
            left: text_left,
            top: pill.y + (1.0 - tt) * 4.0,
            right: text_right,
            bottom: pill.y + pill.height + (1.0 - tt) * 4.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, in_alpha));
            self.d2d_context.DrawText(
                &title_w,
                &self.subtitle_format,
                &text_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    unsafe fn draw_detached_bubble(
        &self,
        rect: PillRect,
        sec: &SecondaryBubbleSnapshot,
        opacity: f32,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let hovered = hits.hovered == Some(ControlId::DetachedBubble);
        let pressed = hits.pressed == Some(ControlId::DetachedBubble);
        let bg = if pressed {
            theme.accent
        } else if hovered {
            RgbaColor {
                r: (theme.background.r + 0.08).min(1.0),
                g: (theme.background.g + 0.08).min(1.0),
                b: (theme.background.b + 0.1).min(1.0),
                a: 1.0,
            }
        } else {
            theme.background
        };

        let circle = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x,
                top: rect.y,
                right: rect.x + rect.width,
                bottom: rect.y + rect.height,
            },
            radiusX: rect.radius,
            radiusY: rect.radius,
        };
        let ring_color = if sec.progress.is_some() {
            sec.accent
        } else {
            theme.surface
        };
        let text_color = if pressed { theme.background } else { theme.text };
        let glyph_w: Vec<u16> = sec.glyph.encode_utf16().collect();
        let d2d_r = circle.rect;

        unsafe {
            self.dot_brush.SetColor(&to_d2d_color(bg, opacity * 0.96));
            self.d2d_context
                .FillRoundedRectangle(&circle, &self.dot_brush);
            self.dot_brush
                .SetColor(&to_d2d_color(ring_color, opacity * 0.9));
            self.d2d_context
                .DrawRoundedRectangle(&circle, &self.dot_brush, 1.5, None);
            self.text_brush
                .SetColor(&to_d2d_color(text_color, opacity));
            self.d2d_context.DrawText(
                &glyph_w,
                &self.center_format,
                &d2d_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        hits.push(HitRegion {
            id: ControlId::DetachedBubble,
            rect: RectF::new(rect.x, rect.y, rect.width, rect.height),
            cursor: CursorKind::Pointer,
            action: UiAction::SwapDetachedBubble,
            draggable: false,
            slider: false,
        });
    }

    unsafe fn draw_transient_alert(
        &self,
        pill: PillRect,
        alert: &TransientAlert,
        snapshot: &UiSnapshot,
        opacity: f32,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        match alert {
            TransientAlert::SystemOsd(kind) => unsafe {
                self.draw_system_osd(pill.x, pill.y, pill.width, pill.height, *kind, opacity, theme);
            },
            TransientAlert::Notification(notif) => unsafe {
                self.draw_notification_pill(
                    pill,
                    notif,
                    snapshot.alert_pending_count,
                    snapshot.alert_progress,
                    opacity,
                    theme,
                    hits,
                );
            },
            TransientAlert::TodoDue {
                id,
                title,
                due_label,
            } => unsafe {
                self.draw_todo_due_pill(
                    pill,
                    *id,
                    title,
                    due_label,
                    snapshot.alert_pending_count,
                    snapshot.alert_progress,
                    opacity,
                    theme,
                    hits,
                );
            },
            TransientAlert::DeviceBanner {
                title,
                subtitle,
                accent,
            } => {
                let cy = pill.y + pill.height * 0.5;
                let dot = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill.x + 14.0,
                        top: cy - 5.0,
                        right: pill.x + 24.0,
                        bottom: cy + 5.0,
                    },
                    radiusX: 5.0,
                    radiusY: 5.0,
                };
                let tw: Vec<u16> = title.encode_utf16().collect();
                let sw: Vec<u16> = subtitle.encode_utf16().collect();
                let tr = D2D_RECT_F {
                    left: pill.x + 32.0,
                    top: pill.y + 5.0,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + 23.0,
                };
                let sr = D2D_RECT_F {
                    left: pill.x + 32.0,
                    top: pill.y + 22.0,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + 39.0,
                };
                unsafe {
                    self.dot_brush.SetColor(&to_d2d_color(*accent, opacity));
                    self.d2d_context.FillRoundedRectangle(&dot, &self.dot_brush);
                    self.text_brush.SetColor(&to_d2d_color(theme.text, opacity));
                    self.d2d_context.DrawText(
                        &tw,
                        &self.title_format,
                        &tr,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.text, opacity * 0.7));
                    self.d2d_context.DrawText(
                        &sw,
                        &self.subtitle_format,
                        &sr,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            TransientAlert::PrivacyBanner {
                title,
                app,
                is_camera,
                accent,
            } => {
                let cy = pill.y + pill.height * 0.5;
                let ring = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill.x + 12.0,
                        top: cy - 8.0,
                        right: pill.x + 28.0,
                        bottom: cy + 8.0,
                    },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                let dot = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill.x + 17.0,
                        top: cy - 3.0,
                        right: pill.x + 23.0,
                        bottom: cy + 3.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                let sub = if !app.is_empty() {
                    app.as_str()
                } else if *is_camera {
                    "Sensor Active"
                } else {
                    "Audio Capture Active"
                };
                let tw: Vec<u16> = title.encode_utf16().collect();
                let sw: Vec<u16> = sub.encode_utf16().collect();
                let tr = D2D_RECT_F {
                    left: pill.x + 36.0,
                    top: pill.y + 4.0,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + 22.0,
                };
                let sr = D2D_RECT_F {
                    left: pill.x + 36.0,
                    top: pill.y + 20.0,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + 37.0,
                };
                unsafe {
                    self.dot_brush
                        .SetColor(&to_d2d_color(*accent, opacity * 0.25));
                    self.d2d_context.FillRoundedRectangle(&ring, &self.dot_brush);
                    self.dot_brush.SetColor(&to_d2d_color(*accent, opacity));
                    self.d2d_context.FillRoundedRectangle(&dot, &self.dot_brush);
                    self.text_brush.SetColor(&to_d2d_color(theme.text, opacity));
                    self.d2d_context.DrawText(
                        &tw,
                        &self.title_format,
                        &tr,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.text_muted, opacity * 0.9));
                    self.d2d_context.DrawText(
                        &sw,
                        &self.subtitle_format,
                        &sr,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
        }
    }

    unsafe fn draw_timer_alert_banner(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let label_w: Vec<u16> = "Timer Done! 00:00".encode_utf16().collect();
        let text_r = D2D_RECT_F {
            left: pill.x + 14.0,
            top: pill.y,
            right: pill.x + pill.width - 118.0,
            bottom: pill.y + pill.height,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &label_w,
                &self.title_format,
                &text_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.draw_button(
                ControlId::TimerAddMinute,
                RectF::new(pill.x + pill.width - 114.0, pill.y + 10.0, 44.0, 24.0),
                7.0,
                "+1m",
                false,
                snapshot.content_opacity,
                theme,
                UiAction::TimerAddMinute,
                false,
                hits,
            );
            self.draw_button(
                ControlId::TimerDismissAlert,
                RectF::new(pill.x + pill.width - 64.0, pill.y + 10.0, 52.0, 24.0),
                7.0,
                "Dismiss",
                true,
                snapshot.content_opacity,
                theme,
                UiAction::TimerDismissAlert,
                false,
                hits,
            );
        }
    }

    unsafe fn draw_system_osd(
        &self,
        px: f32,
        py: f32,
        pw: f32,
        ph: f32,
        kind: SystemOsdKind,
        opacity: f32,
        theme: &ThemeConfig,
    ) {
        let pres = present_system_osd(kind, theme);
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
                .SetColor(&to_d2d_color(theme.text, opacity));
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
                        .SetColor(&to_d2d_color(pres.accent, opacity));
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
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let content_top = pill.y + 34.0;
        let art_rect = RectF::new(pill.x + 14.0, content_top, 60.0, 60.0);
        let tt = self.track_transition_t();

        if tt < 1.0 {
            let out_scale = 1.0 - tt * 0.08;
            let in_scale = 0.92 + tt * 0.08;
            if let Some(ref prev_bmp) = self.prev_bitmap {
                unsafe {
                    self.draw_rounded_bitmap(
                        prev_bmp,
                        scale_rect_centered(art_rect, out_scale),
                        12.0 * out_scale,
                        (1.0 - tt) * snapshot.content_opacity,
                    );
                }
            }
            unsafe {
                self.draw_media_cover(
                    scale_rect_centered(art_rect, in_scale),
                    12.0 * in_scale,
                    tt * snapshot.content_opacity,
                    theme,
                );
            }
        } else {
            unsafe {
                self.draw_media_cover(art_rect, 12.0, snapshot.content_opacity, theme);
            }
        }

        let has_badge = snapshot.media_session_count > 1 || !snapshot.media_source_app.is_empty();
        let badge_w = if snapshot.media_session_count > 1 {
            86.0
        } else if has_badge {
            78.0
        } else {
            0.0
        };
        let text_right = if has_badge {
            pill.x + pill.width - badge_w - 20.0
        } else {
            pill.x + pill.width - 16.0
        };

        if tt < 1.0 && !self.prev_title.is_empty() {
            let out_alpha = (1.0 - tt) * snapshot.content_opacity;
            let slide = -tt * 6.0;
            let pw: Vec<u16> = self.prev_title.encode_utf16().collect();
            let aw: Vec<u16> = self.prev_artist.encode_utf16().collect();
            let tr = D2D_RECT_F {
                left: pill.x + 82.0,
                top: content_top + slide,
                right: text_right,
                bottom: content_top + 19.0 + slide,
            };
            let ar = D2D_RECT_F {
                left: pill.x + 82.0,
                top: content_top + 18.0 + slide,
                right: text_right,
                bottom: content_top + 35.0 + slide,
            };
            unsafe {
                self.text_brush.SetColor(&to_d2d_color(theme.text, out_alpha));
                self.d2d_context.DrawText(
                    &pw,
                    &self.title_format,
                    &tr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, out_alpha * 0.65));
                self.d2d_context.DrawText(
                    &aw,
                    &self.subtitle_format,
                    &ar,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        let in_alpha = if tt < 1.0 { tt } else { 1.0 } * snapshot.content_opacity;
        let in_slide = (1.0 - tt) * 6.0;
        let title_str = if snapshot.title.is_empty() {
            "No Media Playing"
        } else {
            snapshot.title.as_str()
        };
        let artist_str = if snapshot.artist.is_empty() {
            "Play audio in any app to control"
        } else {
            snapshot.artist.as_str()
        };

        let title_w: Vec<u16> = title_str.encode_utf16().collect();
        let artist_w: Vec<u16> = artist_str.encode_utf16().collect();

        let title_rect = D2D_RECT_F {
            left: pill.x + 82.0,
            top: content_top + in_slide,
            right: text_right,
            bottom: content_top + 19.0 + in_slide,
        };
        let artist_rect = D2D_RECT_F {
            left: pill.x + 82.0,
            top: content_top + 18.0 + in_slide,
            right: text_right,
            bottom: content_top + 35.0 + in_slide,
        };

        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, in_alpha));
            self.d2d_context.DrawText(
                &title_w,
                &self.title_format,
                &title_rect,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, in_alpha * 0.65));
            self.d2d_context.DrawText(
                &artist_w,
                &self.subtitle_format,
                &artist_rect,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        let media_accent = self.lerped_media_accent(theme);

        // Source app badge lives in the Media card's top-right corner so it never collides with top navigation tabs.
        if has_badge {
            let badge_rect = RectF::new(
                pill.x + pill.width - badge_w - 14.0,
                content_top + 1.0,
                badge_w,
                17.0,
            );
            unsafe {
                self.draw_media_source_badge(badge_rect, snapshot, theme, hits);
            }
        }

        let vis_x = pill.x + 82.0;
        let vis_bottom = pill.y + 92.0;
        unsafe {
            self.dot_brush
                .SetColor(&to_d2d_color(media_accent, snapshot.content_opacity.max(0.85)));
        }
        for (i, &val) in snapshot.bars.iter().take(VISUALIZER_BARS).enumerate() {
            let bar_h = 2.5 + val.clamp(0.0, 1.0) * 16.5;
            let bx = vis_x + (i as f32) * 8.6;
            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bx,
                    top: vis_bottom - bar_h,
                    right: bx + 4.8,
                    bottom: vis_bottom,
                },
                radiusX: 2.4,
                radiusY: 2.4,
            };
            unsafe {
                self.d2d_context
                    .FillRoundedRectangle(&bar, &self.dot_brush);
            }
        }

        let has_duration = !snapshot.media_duration_text.is_empty();
        let seek_left = if has_duration { pill.x + 48.0 } else { pill.x + 14.0 };
        let seek_right = if has_duration {
            pill.x + pill.width - 48.0
        } else {
            pill.x + pill.width - 14.0
        };
        if has_duration {
            let ew: Vec<u16> = snapshot.media_elapsed_text.encode_utf16().collect();
            let dw: Vec<u16> = snapshot.media_duration_text.encode_utf16().collect();
            let er = D2D_RECT_F {
                left: pill.x + 12.0,
                top: pill.y + 98.0,
                right: seek_left - 4.0,
                bottom: pill.y + 112.0,
            };
            let dr = D2D_RECT_F {
                left: seek_right + 4.0,
                top: pill.y + 98.0,
                right: pill.x + pill.width - 12.0,
                bottom: pill.y + 112.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity * 0.65));
                self.d2d_context.DrawText(
                    &ew,
                    &self.center_format,
                    &er,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.d2d_context.DrawText(
                    &dw,
                    &self.center_format,
                    &dr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        let seek_rect = RectF::new(
            seek_left,
            pill.y + 98.0,
            (seek_right - seek_left).max(20.0),
            14.0,
        );
        unsafe {
            self.draw_media_playbar(
                seek_rect,
                snapshot.media_position_ratio,
                snapshot.seek_bar_hover_t,
                media_accent,
                snapshot.content_opacity,
                theme,
                hits,
            );
        }

        let btn_y = pill.y + 70.0;
        let right_edge = pill.x + pill.width - 14.0;
        let play_glyph = if snapshot.playback == PlaybackState::Playing {
            TransportGlyph::Pause
        } else {
            TransportGlyph::Play
        };
        let controls = [
            (
                ControlId::MediaPrev,
                RectF::new(right_edge - 92.0, btn_y, 26.0, 24.0),
                TransportGlyph::Previous,
                UiAction::MediaPrev,
                false,
            ),
            (
                ControlId::MediaPlayPause,
                RectF::new(right_edge - 62.0, btn_y, 28.0, 24.0),
                play_glyph,
                UiAction::MediaPlayPause,
                snapshot.playback == PlaybackState::Playing,
            ),
            (
                ControlId::MediaNext,
                RectF::new(right_edge - 30.0, btn_y, 26.0, 24.0),
                TransportGlyph::Next,
                UiAction::MediaNext,
                false,
            ),
        ];

        for (id, rect, glyph, action, active) in controls {
            unsafe {
                self.draw_media_transport_button(
                    id,
                    rect,
                    glyph,
                    active,
                    media_accent,
                    snapshot.content_opacity,
                    theme,
                    action,
                    hits,
                );
            }
        }
    }

    unsafe fn draw_compact_activity(
        &self,
        pill: PillRect,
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
        pill: PillRect,
        act: &ActivitySnapshot,
        opacity: f32,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let accent = status_color(act.status, act.accent, theme);
        let content_top = pill.y + 34.0;
        let badge = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pill.x + 16.0,
                top: content_top + 4.0,
                right: pill.x + 28.0,
                bottom: content_top + 16.0,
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
            top: content_top,
            right: pill.x + pill.width - 76.0,
            bottom: content_top + 22.0,
        };
        let sub_r = D2D_RECT_F {
            left: pill.x + 36.0,
            top: content_top + 22.0,
            right: pill.x + pill.width - 20.0,
            bottom: content_top + 42.0,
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
            self.draw_button(
                ControlId::ActivityDismiss,
                RectF::new(pill.x + pill.width - 68.0, content_top, 52.0, 22.0),
                6.0,
                "Dismiss",
                false,
                opacity,
                theme,
                UiAction::ActivityDismiss,
                false,
                hits,
            );
        }

        if let Some(progress) = act.progress {
            let track_x = pill.x + 18.0;
            let track_w = (pill.width - 36.0).max(20.0);
            let track_y = pill.y + 98.0;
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
        pill: PillRect,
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
        pill: PillRect,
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
        let prefix = match snapshot.timer.mode {
            TimerMode::Countdown => "TIMER",
            TimerMode::Stopwatch => "WATCH",
        };
        let label = format!("{prefix} {}", snapshot.timer.formatted);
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
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let content_top = pill.y + 34.0;
        let content_h = (pill.height - 46.0).max(160.0);
        let gap = 10.0;
        let left_w = 262.0;
        let right_w = (pill.width - 28.0 - left_w - gap).max(180.0);

        let left_card = RectF::new(pill.x + 14.0, content_top, left_w, content_h);
        let right_card = RectF::new(left_card.x + left_w + gap, content_top, right_w, content_h);

        unsafe {
            self.draw_bento_card_shell(left_card, snapshot.content_opacity, theme);
            self.draw_bento_card_shell(right_card, snapshot.content_opacity, theme);
            self.draw_timer_left_card(left_card, snapshot, theme, hits);
            self.draw_todo_right_card(right_card, snapshot, theme, hits);
        }
    }

    unsafe fn draw_timer_left_card(
        &self,
        card: RectF,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        hits.push_scroll_zone(card, ScrollTarget::TimerMinutes);

        let mode_title = match snapshot.timer.mode {
            TimerMode::Countdown => "Focus Timer",
            TimerMode::Stopwatch => "Stopwatch",
        };
        let hw: Vec<u16> = mode_title.encode_utf16().collect();
        let hr = D2D_RECT_F {
            left: card.x + 12.0,
            top: card.y + 8.0,
            right: card.x + card.width - 82.0,
            bottom: card.y + 24.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &hw,
                &self.title_format,
                &hr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            let mode_btn = match snapshot.timer.mode {
                TimerMode::Countdown => "Stopwatch",
                TimerMode::Stopwatch => "Timer",
            };
            self.draw_button(
                ControlId::TimerModeToggle,
                RectF::new(card.x + card.width - 78.0, card.y + 7.0, 68.0, 18.0),
                6.0,
                mode_btn,
                false,
                snapshot.content_opacity,
                theme,
                UiAction::TimerToggleMode,
                false,
                hits,
            );
        }

        let ring_cx = card.x + card.width * 0.5;
        let ring_cy = card.y + 82.0;
        let radius = 43.0;
        let ring_color = if snapshot.timer.alert_active {
            RgbaColor::from_rgb_u8(0xF5, 0x9E, 0x0B)
        } else {
            theme.accent
        };

        unsafe {
            let track_ellipse = D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: ring_cx,
                    y: ring_cy,
                },
                radiusX: radius,
                radiusY: radius,
            };
            self.dot_brush
                .SetColor(&to_d2d_color(theme.surface, snapshot.content_opacity * 0.95));
            self.d2d_context
                .DrawEllipse(&track_ellipse, &self.dot_brush, 4.5, None);

            let prog = snapshot.timer.progress.clamp(0.0, 1.0);
            if prog >= 0.999 {
                self.dot_brush
                    .SetColor(&to_d2d_color(ring_color, snapshot.content_opacity));
                self.d2d_context
                    .DrawEllipse(&track_ellipse, &self.dot_brush, 4.5, None);
            } else if prog > 0.005 {
                if let Ok(arc_geom) = self.d2d_factory.CreatePathGeometry() {
                    if let Ok(sink) = arc_geom.Open() {
                        let start_angle = -std::f32::consts::FRAC_PI_2;
                        let sweep = prog * std::f32::consts::TAU;
                        let end_angle = start_angle + sweep;
                        let start_pt = D2D_POINT_2F {
                            x: ring_cx + radius * start_angle.cos(),
                            y: ring_cy + radius * start_angle.sin(),
                        };
                        let end_pt = D2D_POINT_2F {
                            x: ring_cx + radius * end_angle.cos(),
                            y: ring_cy + radius * end_angle.sin(),
                        };
                        sink.BeginFigure(start_pt, D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&D2D1_ARC_SEGMENT {
                            point: end_pt,
                            size: D2D_SIZE_F {
                                width: radius,
                                height: radius,
                            },
                            rotationAngle: 0.0,
                            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                            arcSize: if sweep > std::f32::consts::PI {
                                D2D1_ARC_SIZE_LARGE
                            } else {
                                D2D1_ARC_SIZE_SMALL
                            },
                        });
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        let _ = sink.Close();
                        self.dot_brush
                            .SetColor(&to_d2d_color(ring_color, snapshot.content_opacity));
                        self.d2d_context
                            .DrawGeometry(&arc_geom, &self.dot_brush, 4.5, None);
                    }
                }
            }

            let digits = if snapshot.timer.alert_active {
                "00:00"
            } else {
                snapshot.timer.formatted.as_str()
            };
            let dw: Vec<u16> = digits.encode_utf16().collect();
            let dr = D2D_RECT_F {
                left: ring_cx - radius,
                top: ring_cy - 26.0,
                right: ring_cx + radius,
                bottom: ring_cy + 8.0,
            };
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            if let Ok(layout) = self._dwrite_factory.CreateTextLayout(
                &dw,
                &self.timer_format,
                radius * 2.0,
                34.0,
            ) {
                if let Some(ref typo) = self.timer_typography {
                    let _ = layout.SetTypography(
                        typo,
                        DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: dw.len() as u32,
                        },
                    );
                }
                self.d2d_context.DrawTextLayout(
                    D2D_POINT_2F {
                        x: dr.left,
                        y: dr.top,
                    },
                    &layout,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            } else {
                self.d2d_context.DrawText(
                    &dw,
                    &self.timer_format,
                    &dr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            let center_hint = if snapshot.timer.alert_active {
                "Time's Up"
            } else if snapshot.timer.mode == TimerMode::Countdown
                && snapshot.timer.status != TimerStatus::Running
            {
                "Scroll ±1m"
            } else if snapshot.timer.status == TimerStatus::Running {
                "Running"
            } else {
                "Paused"
            };
            let chw: Vec<u16> = center_hint.encode_utf16().collect();
            let chr = D2D_RECT_F {
                left: ring_cx - radius,
                top: ring_cy + 8.0,
                right: ring_cx + radius,
                bottom: ring_cy + 24.0,
            };
            self.text_brush
                .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &chw,
                &self.small_center_format,
                &chr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        let preset_y = card.y + 138.0;
        let presets = [
            (ControlId::TimerPreset(1), "1m", UiAction::TimerSetPreset(1)),
            (ControlId::TimerPreset(5), "5m", UiAction::TimerSetPreset(5)),
            (ControlId::TimerPreset(15), "15m", UiAction::TimerSetPreset(15)),
            (ControlId::TimerPreset(25), "25m", UiAction::TimerSetPreset(25)),
            (ControlId::TimerAddMinute, "+1m", UiAction::TimerAddMinute),
        ];
        let chip_w = 43.0;
        let chip_gap = 5.0;
        let row_left = card.x + (card.width - (chip_w * 5.0 + chip_gap * 4.0)) * 0.5;
        for (idx, (id, lbl, act)) in presets.into_iter().enumerate() {
            unsafe {
                self.draw_button(
                    id,
                    RectF::new(row_left + (idx as f32) * (chip_w + chip_gap), preset_y, chip_w, 20.0),
                    6.0,
                    lbl,
                    false,
                    snapshot.content_opacity,
                    theme,
                    act,
                    false,
                    hits,
                );
            }
        }

        let act_y = card.y + 168.0;
        let btn_w = ((card.width - 32.0) * 0.5).max(80.0);
        if snapshot.timer.alert_active {
            unsafe {
                self.draw_button(
                    ControlId::TimerAddMinute,
                    RectF::new(card.x + 12.0, act_y, btn_w, 26.0),
                    8.0,
                    "+1 min",
                    false,
                    snapshot.content_opacity,
                    theme,
                    UiAction::TimerAddMinute,
                    false,
                    hits,
                );
                self.draw_button(
                    ControlId::TimerDismissAlert,
                    RectF::new(card.x + 20.0 + btn_w, act_y, btn_w, 26.0),
                    8.0,
                    "Dismiss",
                    true,
                    snapshot.content_opacity,
                    theme,
                    UiAction::TimerDismissAlert,
                    false,
                    hits,
                );
            }
        } else {
            let toggle_label = match snapshot.timer.status {
                TimerStatus::Running => "Pause",
                TimerStatus::Paused => "Resume",
                _ => "Start",
            };
            unsafe {
                self.draw_button(
                    ControlId::TimerToggle,
                    RectF::new(card.x + 12.0, act_y, btn_w, 26.0),
                    8.0,
                    toggle_label,
                    snapshot.timer.status == TimerStatus::Running,
                    snapshot.content_opacity,
                    theme,
                    UiAction::TimerToggle,
                    false,
                    hits,
                );
                self.draw_button(
                    ControlId::TimerReset,
                    RectF::new(card.x + 20.0 + btn_w, act_y, btn_w, 26.0),
                    8.0,
                    "Reset",
                    false,
                    snapshot.content_opacity,
                    theme,
                    UiAction::TimerReset,
                    false,
                    hits,
                );
            }
        }
    }

    unsafe fn draw_todo_right_card(
        &self,
        card: RectF,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        hits.push_scroll_zone(card, ScrollTarget::TodoList);

        let header = if snapshot.todos.is_empty() {
            "To-Do".to_string()
        } else {
            format!("To-Do ({})", snapshot.todo_open_count)
        };
        let hw: Vec<u16> = header.encode_utf16().collect();
        let hr = D2D_RECT_F {
            left: card.x + 12.0,
            top: card.y + 8.0,
            right: card.x + card.width - 68.0,
            bottom: card.y + 24.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &hw,
                &self.title_format,
                &hr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.draw_button(
                ControlId::TodoAddBtn,
                RectF::new(card.x + card.width - 62.0, card.y + 7.0, 52.0, 18.0),
                6.0,
                "+ Add",
                true,
                snapshot.content_opacity,
                theme,
                UiAction::OpenAddTodoDialog,
                false,
                hits,
            );
        }

        if snapshot.todos.is_empty() {
            let ew: Vec<u16> = "No tasks yet — click + Add".encode_utf16().collect();
            let er = D2D_RECT_F {
                left: card.x + 14.0,
                top: card.y + 68.0,
                right: card.x + card.width - 14.0,
                bottom: card.y + 110.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &ew,
                    &self.center_format,
                    &er,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            return;
        }

        let row_h = 37.0;
        let row_gap = 5.0;
        let row_x = card.x + 10.0;
        let row_w = card.width - 20.0;
        let list_y = card.y + 32.0;

        for (slot, (idx, item)) in snapshot
            .todos
            .iter()
            .enumerate()
            .skip(snapshot.todo_scroll)
            .take(4)
            .enumerate()
        {
            let ry = list_y + (slot as f32) * (row_h + row_gap);
            let check_id = ControlId::TodoCheck(idx);
            let del_id = ControlId::TodoDelete(idx);
            let row_hovered =
                hits.hovered == Some(check_id) || hits.hovered == Some(del_id);

            let row_bg = if row_hovered {
                RgbaColor {
                    r: (theme.surface.r + 0.08).min(1.0),
                    g: (theme.surface.g + 0.08).min(1.0),
                    b: (theme.surface.b + 0.10).min(1.0),
                    a: theme.surface.a,
                }
            } else {
                theme.surface
            };
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: row_x,
                    top: ry,
                    right: row_x + row_w,
                    bottom: ry + row_h,
                },
                radiusX: 8.0,
                radiusY: 8.0,
            };
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(row_bg, snapshot.content_opacity * 0.92));
                self.d2d_context.FillRoundedRectangle(&rr, &self.dot_brush);
            }

            let chk_rect = RectF::new(row_x + 4.0, ry + 5.0, 24.0, 26.0);
            let c_cx = row_x + 15.0;
            let c_cy = ry + row_h * 0.5;
            let circle = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: c_cx - 6.5,
                    top: c_cy - 6.5,
                    right: c_cx + 6.5,
                    bottom: c_cy + 6.5,
                },
                radiusX: 6.5,
                radiusY: 6.5,
            };
            unsafe {
                if item.completed {
                    self.dot_brush
                        .SetColor(&to_d2d_color(theme.accent, snapshot.content_opacity));
                    self.d2d_context
                        .FillRoundedRectangle(&circle, &self.dot_brush);
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.background, snapshot.content_opacity));
                    self.d2d_context.DrawLine(
                        D2D_POINT_2F {
                            x: c_cx - 3.2,
                            y: c_cy + 0.2,
                        },
                        D2D_POINT_2F {
                            x: c_cx - 0.6,
                            y: c_cy + 2.8,
                        },
                        &self.text_brush,
                        1.5,
                        None,
                    );
                    self.d2d_context.DrawLine(
                        D2D_POINT_2F {
                            x: c_cx - 0.6,
                            y: c_cy + 2.8,
                        },
                        D2D_POINT_2F {
                            x: c_cx + 3.4,
                            y: c_cy - 2.4,
                        },
                        &self.text_brush,
                        1.5,
                        None,
                    );
                } else {
                    self.dot_brush
                        .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity * 0.85));
                    self.d2d_context
                        .DrawRoundedRectangle(&circle, &self.dot_brush, 1.4, None);
                }
            }
            hits.push(HitRegion {
                id: check_id,
                rect: chk_rect,
                cursor: CursorKind::Pointer,
                action: UiAction::TodoToggle(idx),
                draggable: false,
                slider: false,
            });

            let (due_text, urgency) = item_due_badge(item, snapshot.now_epoch_secs);
            let has_due = !due_text.is_empty();
            let due_w = if has_due { 64.0 } else { 0.0 };
            let text_left = row_x + 28.0;
            let text_right = (row_x + row_w - due_w - 22.0).max(text_left + 32.0);
            let tw: Vec<u16> = item.title.encode_utf16().collect();
            let tr = D2D_RECT_F {
                left: text_left,
                top: ry,
                right: text_right,
                bottom: ry + row_h,
            };
            let title_col = if item.completed {
                theme.text_muted
            } else {
                theme.text
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(title_col, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &tw,
                    &self.subtitle_format,
                    &tr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                if item.completed {
                    let strike_w = ((item.title.len() as f32) * 5.8).min(text_right - text_left);
                    self.d2d_context.DrawLine(
                        D2D_POINT_2F {
                            x: text_left,
                            y: c_cy,
                        },
                        D2D_POINT_2F {
                            x: text_left + strike_w,
                            y: c_cy,
                        },
                        &self.text_brush,
                        1.0,
                        None,
                    );
                }
            }

            if has_due {
                let due_col = match urgency {
                    DueUrgency::Overdue => RgbaColor::from_rgb_u8(0xEF, 0x44, 0x44),
                    DueUrgency::DueSoon => RgbaColor::from_rgb_u8(0xF5, 0x9E, 0x0B),
                    DueUrgency::Upcoming | DueUrgency::None => theme.text_muted,
                };
                let due_pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: row_x + row_w - due_w - 20.0,
                        top: ry + 9.0,
                        right: row_x + row_w - 22.0,
                        bottom: ry + row_h - 9.0,
                    },
                    radiusX: 5.0,
                    radiusY: 5.0,
                };
                let dw: Vec<u16> = due_text.encode_utf16().collect();
                unsafe {
                    self.dot_brush
                        .SetColor(&to_d2d_color(due_col, snapshot.content_opacity * 0.20));
                    self.d2d_context
                        .FillRoundedRectangle(&due_pill, &self.dot_brush);
                    self.text_brush
                        .SetColor(&to_d2d_color(due_col, snapshot.content_opacity));
                    self.d2d_context.DrawText(
                        &dw,
                        &self.small_center_format,
                        &due_pill.rect,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            unsafe {
                self.draw_button(
                    del_id,
                    RectF::new(row_x + row_w - 20.0, ry + 9.0, 16.0, 19.0),
                    4.0,
                    "×",
                    false,
                    snapshot.content_opacity,
                    theme,
                    UiAction::TodoDelete(idx),
                    false,
                    hits,
                );
            }
        }

        if snapshot.todos.len() > 4 {
            let start = snapshot.todo_scroll + 1;
            let end = (snapshot.todo_scroll + 4).min(snapshot.todos.len());
            let ind = format!("{start}–{end} / {}", snapshot.todos.len());
            let iw: Vec<u16> = ind.encode_utf16().collect();
            let ir = D2D_RECT_F {
                left: card.x + card.width - 76.0,
                top: card.y + card.height - 16.0,
                right: card.x + card.width - 10.0,
                bottom: card.y + card.height - 2.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity * 0.8));
                self.d2d_context.DrawText(
                    &iw,
                    &self.small_center_format,
                    &ir,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }

    unsafe fn draw_expanded_audio(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let vol_pct = (snapshot.volume_level.clamp(0.0, 1.0) * 100.0).round() as u32;
        let header = if snapshot.volume_muted {
            "Master · Muted".to_string()
        } else {
            format!("Master {vol_pct}%")
        };
        let hw: Vec<u16> = header.encode_utf16().collect();
        let hr = D2D_RECT_F {
            left: pill.x + 32.0,
            top: pill.y + 34.0,
            right: pill.x + 128.0,
            bottom: pill.y + 54.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            draw_vector_icon(
                &self.d2d_context,
                &self.text_brush,
                if snapshot.volume_muted {
                    VectorIcon::SpeakerMuted
                } else {
                    VectorIcon::Speaker
                },
                pill.x + 21.0,
                pill.y + 44.0,
                13.0,
            );
            self.d2d_context.DrawText(
                &hw,
                &self.title_format,
                &hr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        let slider_rect = RectF::new(pill.x + 132.0, pill.y + 37.0, pill.width - 282.0, 14.0);
        let track_y = slider_rect.y + 4.0;
        let track = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: slider_rect.x,
                top: track_y,
                right: slider_rect.x + slider_rect.width,
                bottom: track_y + 6.0,
            },
            radiusX: 3.0,
            radiusY: 3.0,
        };
        let fill_ratio = if snapshot.volume_muted {
            0.0
        } else {
            snapshot.volume_level.clamp(0.0, 1.0)
        };
        let fill = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: slider_rect.x,
                top: track_y,
                right: slider_rect.x + slider_rect.width * fill_ratio,
                bottom: track_y + 6.0,
            },
            radiusX: 3.0,
            radiusY: 3.0,
        };
        unsafe {
            self.d2d_context
                .FillRoundedRectangle(&track, &self.surface_brush);
            if fill_ratio > 0.005 {
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.accent, snapshot.content_opacity));
                self.d2d_context
                    .FillRoundedRectangle(&fill, &self.dot_brush);
            }
        }
        hits.push(HitRegion {
            id: ControlId::AudioVolumeSlider,
            rect: slider_rect,
            cursor: CursorKind::Pointer,
            action: UiAction::VolumeSetLevel(snapshot.volume_level),
            draggable: false,
            slider: true,
        });

        unsafe {
            self.draw_button(
                ControlId::AudioMuteToggle,
                RectF::new(pill.x + pill.width - 144.0, pill.y + 34.0, 56.0, 20.0),
                6.0,
                if snapshot.volume_muted { "Unmute" } else { "Mute" },
                snapshot.volume_muted,
                snapshot.content_opacity,
                theme,
                UiAction::VolumeMuteToggle,
                false,
                hits,
            );
            self.draw_button(
                ControlId::AudioOpenWinMixer,
                RectF::new(pill.x + pill.width - 82.0, pill.y + 34.0, 68.0, 20.0),
                6.0,
                "Win Mixer",
                false,
                snapshot.content_opacity,
                theme,
                UiAction::OpenWindowsAudioMixer,
                false,
                hits,
            );
        }

        let dev_chips = format_audio_device_chips(&snapshot.audio_devices);
        let row_y = pill.y + 60.0;
        if dev_chips.is_empty() {
            let fallback_w: Vec<u16> = "Default Playback Output".encode_utf16().collect();
            let fr = D2D_RECT_F {
                left: pill.x + 14.0,
                top: row_y,
                right: pill.x + pill.width - 14.0,
                bottom: row_y + 20.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity * 0.65));
                self.d2d_context.DrawText(
                    &fallback_w,
                    &self.subtitle_format,
                    &fr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        } else {
            let count = dev_chips.len().min(3);
            let gap = 8.0;
            let total_w = (pill.width - 28.0 - gap * (count.saturating_sub(1) as f32)).max(60.0);
            let chip_w = total_w / (count.max(1) as f32);
            for (idx, ((label, glyph), dev)) in dev_chips
                .iter()
                .zip(snapshot.audio_devices.iter())
                .take(3)
                .enumerate()
            {
                let icon = match glyph {
                    AudioDeviceGlyph::Headphones => VectorIcon::Headphones,
                    AudioDeviceGlyph::HeadsetMic => VectorIcon::HeadsetMic,
                    AudioDeviceGlyph::Speaker => VectorIcon::Speaker,
                };
                let rect = RectF::new(
                    pill.x + 14.0 + (idx as f32) * (chip_w + gap),
                    row_y,
                    chip_w,
                    22.0,
                );
                unsafe {
                    self.draw_button_with_icon(
                        ControlId::AudioDevice(idx),
                        rect,
                        7.0,
                        Some(icon),
                        label,
                        dev.is_default,
                        snapshot.content_opacity,
                        theme,
                        UiAction::SelectAudioDevice(idx),
                        false,
                        hits,
                    );
                }
            }
        }

        let mixer_card = RectF::new(
            pill.x + 14.0,
            pill.y + 90.0,
            pill.width - 28.0,
            (pill.height - 102.0).max(80.0),
        );
        unsafe {
            self.draw_bento_card_shell(mixer_card, snapshot.content_opacity, theme);
        }
        hits.push_scroll_zone(mixer_card, ScrollTarget::AppMixerList);

        let mixer_hdr = "App Volume & Device Routing".encode_utf16().collect::<Vec<u16>>();
        let mhr = D2D_RECT_F {
            left: mixer_card.x + 12.0,
            top: mixer_card.y + 6.0,
            right: mixer_card.x + mixer_card.width - 80.0,
            bottom: mixer_card.y + 22.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity * 0.9));
            self.d2d_context.DrawText(
                &mixer_hdr,
                &self.subtitle_format,
                &mhr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        if snapshot.audio_sessions.is_empty() {
            let ew: Vec<u16> = "No active app audio streams".encode_utf16().collect();
            let er = D2D_RECT_F {
                left: mixer_card.x + 12.0,
                top: mixer_card.y + 42.0,
                right: mixer_card.x + mixer_card.width - 12.0,
                bottom: mixer_card.y + 84.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &ew,
                    &self.center_format,
                    &er,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            return;
        }

        if snapshot.audio_sessions.len() > 3 {
            let start = snapshot.audio_mixer_scroll + 1;
            let end = (snapshot.audio_mixer_scroll + 3).min(snapshot.audio_sessions.len());
            let ind = format!("{start}–{end} / {}", snapshot.audio_sessions.len());
            let iw: Vec<u16> = ind.encode_utf16().collect();
            let ir = D2D_RECT_F {
                left: mixer_card.x + mixer_card.width - 76.0,
                top: mixer_card.y + 6.0,
                right: mixer_card.x + mixer_card.width - 10.0,
                bottom: mixer_card.y + 22.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &iw,
                    &self.small_center_format,
                    &ir,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        let row_x = mixer_card.x + 10.0;
        let row_w = mixer_card.width - 20.0;
        let row_h = 38.0;
        let row_gap = 6.0;
        let list_top = mixer_card.y + 27.0;

        for (slot, session) in snapshot
            .audio_sessions
            .iter()
            .skip(snapshot.audio_mixer_scroll)
            .take(3)
            .enumerate()
        {
            let ry = list_top + (slot as f32) * (row_h + row_gap);
            let row_rect = RectF::new(row_x, ry, row_w, row_h);
            let cur_pct = (session.volume.clamp(0.0, 1.0) * 100.0).round() as u8;
            hits.push_scroll_zone(
                row_rect,
                ScrollTarget::AppVolumeRow {
                    pid: session.pid,
                    cur_pct,
                },
            );

            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: row_x,
                    top: ry,
                    right: row_x + row_w,
                    bottom: ry + row_h,
                },
                radiusX: 8.0,
                radiusY: 8.0,
            };
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.surface, snapshot.content_opacity * 0.90));
                self.d2d_context.FillRoundedRectangle(&rr, &self.dot_brush);

                let cached_ico = (!session.exe_path.is_empty())
                    .then(|| self.icon_cache.get(&format!("exe:{}", session.exe_path)))
                    .flatten()
                    .and_then(|o| o.as_ref());
                if let Some(bmp) = cached_ico {
                    self.draw_rounded_bitmap(
                        bmp,
                        RectF::new(row_x + 8.0, ry + 9.0, 20.0, 20.0),
                        5.0,
                        snapshot.content_opacity,
                    );
                } else {
                    self.text_brush
                        .SetColor(&to_d2d_color(theme.accent, snapshot.content_opacity));
                    draw_vector_icon(
                        &self.d2d_context,
                        &self.text_brush,
                        VectorIcon::Speaker,
                        row_x + 18.0,
                        ry + row_h * 0.5,
                        14.0,
                    );
                }

                let nw: Vec<u16> = session.name.encode_utf16().collect();
                let nr = D2D_RECT_F {
                    left: row_x + 34.0,
                    top: ry,
                    right: row_x + 118.0,
                    bottom: ry + row_h,
                };
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &nw,
                    &self.subtitle_format,
                    &nr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                let mute_rect = RectF::new(row_x + 122.0, ry + 8.0, 24.0, 22.0);
                self.draw_button_with_icon(
                    ControlId::AppMute(session.pid),
                    mute_rect,
                    6.0,
                    Some(if session.muted {
                        VectorIcon::SpeakerMuted
                    } else {
                        VectorIcon::Speaker
                    }),
                    "",
                    session.muted,
                    snapshot.content_opacity,
                    theme,
                    UiAction::AppMuteToggle(session.pid),
                    false,
                    hits,
                );

                let app_slider = RectF::new(row_x + 152.0, ry + 12.0, row_w - 318.0, 14.0);
                let app_track_y = app_slider.y + 4.0;
                let a_track = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: app_slider.x,
                        top: app_track_y,
                        right: app_slider.x + app_slider.width,
                        bottom: app_track_y + 5.5,
                    },
                    radiusX: 2.75,
                    radiusY: 2.75,
                };
                let app_fill_ratio = if session.muted {
                    0.0
                } else {
                    session.volume.clamp(0.0, 1.0)
                };
                let a_fill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: app_slider.x,
                        top: app_track_y,
                        right: app_slider.x + app_slider.width * app_fill_ratio,
                        bottom: app_track_y + 5.5,
                    },
                    radiusX: 2.75,
                    radiusY: 2.75,
                };
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.card_surface, snapshot.content_opacity));
                self.d2d_context
                    .FillRoundedRectangle(&a_track, &self.dot_brush);
                if app_fill_ratio > 0.005 {
                    self.dot_brush
                        .SetColor(&to_d2d_color(theme.accent, snapshot.content_opacity));
                    self.d2d_context
                        .FillRoundedRectangle(&a_fill, &self.dot_brush);
                }
                hits.push(HitRegion {
                    id: ControlId::AppVolumeSlider(session.pid),
                    rect: app_slider,
                    cursor: CursorKind::Pointer,
                    action: UiAction::AppVolumeSet {
                        pid: session.pid,
                        level: session.volume,
                    },
                    draggable: false,
                    slider: true,
                });

                let pct_txt = format!("{}%", (app_fill_ratio * 100.0).round() as u32);
                let pw: Vec<u16> = pct_txt.encode_utf16().collect();
                let pr = D2D_RECT_F {
                    left: app_slider.x + app_slider.width + 4.0,
                    top: ry,
                    right: row_x + row_w - 118.0,
                    bottom: ry + row_h,
                };
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &pw,
                    &self.small_center_format,
                    &pr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                let route_label = match &session.routed_device_id {
                    None => "Default".to_string(),
                    Some(id) => snapshot
                        .audio_devices
                        .iter()
                        .zip(dev_chips.iter())
                        .find(|(d, _)| &d.id == id)
                        .map(|(_, (lbl, _))| lbl.clone())
                        .unwrap_or_else(|| "Custom".to_string()),
                };
                self.draw_button(
                    ControlId::AppRoutePill(session.pid),
                    RectF::new(row_x + row_w - 114.0, ry + 8.0, 106.0, 22.0),
                    6.0,
                    &route_label,
                    session.routed_device_id.is_some(),
                    snapshot.content_opacity,
                    theme,
                    UiAction::AppCycleRoute(session.pid),
                    false,
                    hits,
                );
            }
        }
    }

    unsafe fn draw_expanded_shelf(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let count = snapshot.shelf.items.len();
        let header = if snapshot.shelf.drag_hovering {
            "Drop files onto Shelf".to_string()
        } else if count == 0 {
            "Shelf".to_string()
        } else {
            format!("Shelf ({count})")
        };
        let header_w: Vec<u16> = header.encode_utf16().collect();
        let header_r = D2D_RECT_F {
            left: pill.x + 16.0,
            top: pill.y + 34.0,
            right: pill.x + pill.width - 190.0,
            bottom: pill.y + 52.0,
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

        let auto_label = if snapshot.shelf.auto_capture {
            "Auto-Capture"
        } else {
            "Auto Paused"
        };
        unsafe {
            self.draw_button(
                ControlId::ShelfAutoCaptureToggle,
                RectF::new(pill.x + pill.width - 154.0, pill.y + 34.0, 82.0, 18.0),
                6.0,
                auto_label,
                snapshot.shelf.auto_capture,
                snapshot.content_opacity,
                theme,
                UiAction::ShelfToggleAutoCapture,
                false,
                hits,
            );
        }

        if count > 0 {
            unsafe {
                self.draw_button(
                    ControlId::ShelfClear,
                    RectF::new(pill.x + pill.width - 66.0, pill.y + 34.0, 50.0, 18.0),
                    6.0,
                    "Clear",
                    false,
                    snapshot.content_opacity,
                    theme,
                    UiAction::ShelfClear,
                    false,
                    hits,
                );
            }
        }

        if count == 0 {
            let zone_r = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: pill.x + 14.0,
                    top: pill.y + 57.0,
                    right: pill.x + pill.width - 14.0,
                    bottom: pill.y + 110.0,
                },
                radiusX: 11.0,
                radiusY: 11.0,
            };
            let border_col = if snapshot.shelf.drag_hovering {
                theme.accent
            } else {
                RgbaColor {
                    r: 0.45,
                    g: 0.48,
                    b: 0.54,
                    a: 1.0,
                }
            };
            let border_alpha = if snapshot.shelf.drag_hovering {
                snapshot.content_opacity
            } else {
                snapshot.content_opacity * 0.6
            };
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.surface, snapshot.content_opacity * 0.45));
                self.d2d_context
                    .FillRoundedRectangle(&zone_r, &self.dot_brush);
                self.dot_brush
                    .SetColor(&to_d2d_color(border_col, border_alpha));
                self.d2d_context.DrawRoundedRectangle(
                    &zone_r,
                    &self.dot_brush,
                    if snapshot.shelf.drag_hovering { 1.8 } else { 1.2 },
                    self.dashed_stroke.as_ref(),
                );
                self.draw_stacked_cards_icon(
                    pill.x + 42.0,
                    pill.y + 83.0,
                    if snapshot.shelf.drag_hovering {
                        theme.accent
                    } else {
                        theme.text
                    },
                    snapshot.content_opacity * 0.78,
                );
            }

            let primary_w: Vec<u16> = "Drop files or copy anything".encode_utf16().collect();
            let sub_w: Vec<u16> = "They wait here until you need them".encode_utf16().collect();
            let pr = D2D_RECT_F {
                left: pill.x + 70.0,
                top: pill.y + 64.0,
                right: pill.x + pill.width - 24.0,
                bottom: pill.y + 82.0,
            };
            let sr = D2D_RECT_F {
                left: pill.x + 70.0,
                top: pill.y + 82.0,
                right: pill.x + pill.width - 24.0,
                bottom: pill.y + 100.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &primary_w,
                    &self.title_format,
                    &pr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity * 0.6));
                self.d2d_context.DrawText(
                    &sub_w,
                    &self.subtitle_format,
                    &sr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            return;
        }

        if snapshot.shelf.drag_hovering {
            let zone_r = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: pill.x + 10.0,
                    top: pill.y + 54.0,
                    right: pill.x + pill.width - 10.0,
                    bottom: pill.y + 112.0,
                },
                radiusX: 12.0,
                radiusY: 12.0,
            };
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.accent, snapshot.content_opacity));
                self.d2d_context.DrawRoundedRectangle(
                    &zone_r,
                    &self.dot_brush,
                    1.8,
                    self.dashed_stroke.as_ref(),
                );
            }
        }

        let gap = 10.0;
        let card_w = ((pill.width - 28.0 - gap) * 0.5).floor().max(120.0);
        let card_h = 28.0;
        let left_x = pill.x + 14.0;
        let right_x = left_x + card_w + gap;
        let row0_y = pill.y + 57.0;
        let row1_y = pill.y + 90.0;

        for (idx, item) in snapshot.shelf.items.iter().take(4).enumerate() {
            let col = idx % 2;
            let row = idx / 2;
            let x = if col == 0 { left_x } else { right_x };
            let y = if row == 0 { row0_y } else { row1_y };
            let card_rect = RectF::new(x, y, card_w, card_h);

            let card_id = ControlId::ShelfChip(idx);
            let del_id = ControlId::ShelfRemove(idx);
            let hovered = hits.hovered == Some(card_id) || hits.hovered == Some(del_id);
            let pressed = hits.pressed == Some(card_id);
            let flashed = snapshot.shelf.copied_flash_id == Some(item.id);
            let badge_col = shelf_badge_color(item.kind_tag);

            let bg_col = if flashed {
                RgbaColor::from_rgb_u8(0x16, 0xA3, 0x4A)
            } else if pressed {
                theme.accent
            } else if hovered {
                RgbaColor {
                    r: (theme.surface.r + 0.12).min(1.0),
                    g: (theme.surface.g + 0.12).min(1.0),
                    b: (theme.surface.b + 0.14).min(1.0),
                    a: theme.surface.a,
                }
            } else {
                theme.surface
            };

            let card_bg = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x,
                    top: y,
                    right: x + card_w,
                    bottom: y + card_h,
                },
                radiusX: 7.0,
                radiusY: 7.0,
            };
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(bg_col, snapshot.content_opacity * 0.95));
                self.d2d_context
                    .FillRoundedRectangle(&card_bg, &self.dot_brush);
            }

            let file_icon_bmp = item
                .file_path
                .as_ref()
                .and_then(|p| self.icon_cache.get(&format!("file:{}", p.to_string_lossy())))
                .and_then(|opt| opt.as_ref());

            let text_left = if let Some((_, thumb)) =
                self.shelf_thumbs.iter().find(|(id, _)| *id == item.id)
            {
                unsafe {
                    self.draw_rounded_bitmap(
                        thumb,
                        RectF::new(x + 4.0, y + 3.0, 22.0, 22.0),
                        5.0,
                        snapshot.content_opacity,
                    );
                }
                x + 30.0
            } else if let Some(bmp) = file_icon_bmp {
                unsafe {
                    self.draw_rounded_bitmap(
                        bmp,
                        RectF::new(x + 5.0, y + 4.0, 20.0, 20.0),
                        4.0,
                        snapshot.content_opacity,
                    );
                }
                x + 29.0
            } else if matches!(item.kind_tag, "LINK" | "TEXT" | "FILE") {
                let ico = if item.kind_tag == "LINK" {
                    VectorIcon::Globe
                } else {
                    VectorIcon::Document
                };
                unsafe {
                    self.text_brush
                        .SetColor(&to_d2d_color(badge_col, snapshot.content_opacity));
                    draw_vector_icon(
                        &self.d2d_context,
                        &self.text_brush,
                        ico,
                        x + 15.0,
                        y + card_h * 0.5,
                        13.0,
                    );
                }
                x + 27.0
            } else {
                let badge = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: x + 4.0,
                        top: y + 5.0,
                        right: x + 34.0,
                        bottom: y + card_h - 5.0,
                    },
                    radiusX: 4.0,
                    radiusY: 4.0,
                };
                let bw: Vec<u16> = item.kind_tag.encode_utf16().collect();
                unsafe {
                    self.dot_brush
                        .SetColor(&to_d2d_color(badge_col, snapshot.content_opacity * 0.25));
                    self.d2d_context
                        .FillRoundedRectangle(&badge, &self.dot_brush);
                    self.text_brush
                        .SetColor(&to_d2d_color(badge_col, snapshot.content_opacity));
                    self.d2d_context.DrawText(
                        &bw,
                        &self.center_format,
                        &badge.rect,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                x + 38.0
            };

            let display_text = if flashed {
                "Copied".to_string()
            } else {
                item.title.clone()
            };
            let tw: Vec<u16> = display_text.encode_utf16().collect();
            let tr = D2D_RECT_F {
                left: text_left,
                top: y,
                right: x + card_w - 22.0,
                bottom: y + card_h,
            };
            let tc = if pressed || flashed {
                theme.background
            } else {
                theme.text
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(tc, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &tw,
                    &self.subtitle_format,
                    &tr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            hits.push(HitRegion {
                id: card_id,
                rect: card_rect,
                cursor: CursorKind::Pointer,
                action: UiAction::ShelfRecallItem(idx),
                draggable: item.is_file,
                slider: false,
            });

            if hovered {
                unsafe {
                    self.draw_button(
                        del_id,
                        RectF::new(x + card_w - 19.0, y + 4.0, 15.0, 17.0),
                        4.0,
                        "x",
                        false,
                        snapshot.content_opacity,
                        theme,
                        UiAction::ShelfRemove(idx),
                        false,
                        hits,
                    );
                }
            }
        }
    }

    unsafe fn draw_expanded_sysmon(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
    ) {
        let s = &snapshot.sysmon.latest;
        let gap = 10.0;
        let card_w = ((pill.width - 28.0 - gap) * 0.5).floor().max(120.0);
        let card_h = ((pill.height - 46.0 - gap) * 0.5).clamp(44.0, 104.0);
        let left_x = pill.x + 14.0;
        let right_x = left_x + card_w + gap;
        let row0_y = pill.y + 34.0;
        let row1_y = row0_y + card_h + gap;

        let cpu_val = format!("{:.0}%", s.cpu_pct);
        let mem_val = if s.mem_total_gb > 0.1 {
            format!("{:.0}% ({:.1}G)", s.mem_pct, s.mem_used_gb)
        } else {
            format!("{:.0}%", s.mem_pct)
        };
        let disk_val = if s.disk_mb_s >= 0.05 {
            format!("{:.1}M/s", s.disk_mb_s)
        } else {
            format!("{:.0}%", s.disk_pct)
        };
        let net_val = format_rate_kbps(s.net_kbps);

        unsafe {
            self.draw_sparkline_card(
                RectF::new(left_x, row0_y, card_w, card_h),
                VectorIcon::Cpu,
                "CPU",
                &cpu_val,
                &snapshot.sysmon.cpu_hist,
                1.0,
                snapshot.sysmon.sub_t,
                RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8),
                snapshot.content_opacity,
                theme,
            );
            self.draw_sparkline_card(
                RectF::new(right_x, row0_y, card_w, card_h),
                VectorIcon::Memory,
                "MEM",
                &mem_val,
                &snapshot.sysmon.mem_hist,
                1.0,
                snapshot.sysmon.sub_t,
                RgbaColor::from_rgb_u8(0x22, 0xC5, 0x5E),
                snapshot.content_opacity,
                theme,
            );
            self.draw_sparkline_card(
                RectF::new(left_x, row1_y, card_w, card_h),
                VectorIcon::Disk,
                "DISK",
                &disk_val,
                &snapshot.sysmon.disk_mb_s_hist,
                snapshot.sysmon_disk_ceil.max(1.0),
                snapshot.sysmon.sub_t,
                RgbaColor::from_rgb_u8(0xF5, 0x9E, 0x0B),
                snapshot.content_opacity,
                theme,
            );
            self.draw_sparkline_card(
                RectF::new(right_x, row1_y, card_w, card_h),
                VectorIcon::Network,
                "NET",
                &net_val,
                &snapshot.sysmon.net_kbps_hist,
                snapshot.sysmon_net_ceil.max(64.0),
                snapshot.sysmon.sub_t,
                RgbaColor::from_rgb_u8(0xA7, 0x8B, 0xFA),
                snapshot.content_opacity,
                theme,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_sparkline_card(
        &self,
        rect: RectF,
        icon: VectorIcon,
        title: &str,
        value: &str,
        history: &[f32],
        y_ceil: f32,
        sub_t: f32,
        accent: RgbaColor,
        opacity: f32,
        theme: &ThemeConfig,
    ) {
        let card_bg = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x,
                top: rect.y,
                right: rect.x + rect.width,
                bottom: rect.y + rect.height,
            },
            radiusX: 8.0,
            radiusY: 8.0,
        };
        let label_r = D2D_RECT_F {
            left: rect.x + 22.0,
            top: rect.y + 3.0,
            right: rect.x + 62.0,
            bottom: rect.y + 18.0,
        };
        let val_r = D2D_RECT_F {
            left: rect.x + 62.0,
            top: rect.y + 3.0,
            right: rect.x + rect.width - 8.0,
            bottom: rect.y + 18.0,
        };
        let title_w: Vec<u16> = title.encode_utf16().collect();
        let value_w: Vec<u16> = value.encode_utf16().collect();

        unsafe {
            self.dot_brush
                .SetColor(&to_d2d_color(theme.surface, opacity * 0.9));
            self.d2d_context
                .FillRoundedRectangle(&card_bg, &self.dot_brush);

            self.text_brush
                .SetColor(&to_d2d_color(accent, opacity));
            draw_vector_icon(
                &self.d2d_context,
                &self.text_brush,
                icon,
                rect.x + 13.0,
                rect.y + 10.5,
                11.0,
            );
            self.d2d_context.DrawText(
                &title_w,
                &self.subtitle_format,
                &label_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            self.text_brush
                .SetColor(&to_d2d_color(theme.text, opacity * 0.92));
            self.d2d_context.DrawText(
                &value_w,
                &self.subtitle_format,
                &val_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        if history.len() >= 4 {
            let graph_x = rect.x + 8.0;
            let graph_w = (rect.width - 16.0).max(8.0);
            let graph_bottom = rect.y + rect.height - 14.0;
            let graph_h = (rect.height - 34.0).clamp(16.0, 58.0);
            let graph_top = graph_bottom - graph_h;
            let intervals = (history.len().saturating_sub(2)).max(1) as f32;
            let step_dx = graph_w / intervals;
            let shift_x = sub_t.clamp(0.0, 1.0) * step_dx;

            let pts: Vec<(f32, f32)> = history
                .iter()
                .enumerate()
                .map(|(i, &val)| {
                    let norm = (val / y_ceil.max(1e-4)).clamp(0.0, 1.0);
                    let x = graph_x + (i as f32) * step_dx - shift_x;
                    let y = graph_bottom - norm * graph_h;
                    (x, y)
                })
                .collect();

            let clip_rect = D2D_RECT_F {
                left: graph_x,
                top: graph_top - 1.5,
                right: graph_x + graph_w,
                bottom: graph_bottom + 1.0,
            };

            unsafe {
                self.d2d_context
                    .PushAxisAlignedClip(&clip_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                if let (Ok(stroke_path), Ok(area_path)) = (
                    self.d2d_factory.CreatePathGeometry(),
                    self.d2d_factory.CreatePathGeometry(),
                ) {
                    if let (Ok(s_sink), Ok(a_sink)) = (stroke_path.Open(), area_path.Open()) {
                        s_sink.BeginFigure(
                            D2D_POINT_2F { x: pts[0].0, y: pts[0].1 },
                            D2D1_FIGURE_BEGIN_HOLLOW,
                        );
                        a_sink.BeginFigure(
                            D2D_POINT_2F {
                                x: pts[0].0,
                                y: graph_bottom,
                            },
                            D2D1_FIGURE_BEGIN_FILLED,
                        );
                        a_sink.AddLine(D2D_POINT_2F { x: pts[0].0, y: pts[0].1 });

                        let n = pts.len();
                        for i in 0..(n - 1) {
                            let p0 = pts[i.saturating_sub(1)];
                            let p1 = pts[i];
                            let p2 = pts[i + 1];
                            let p3 = pts[(i + 2).min(n - 1)];
                            let ((c1x, c1y), (c2x, c2y)) =
                                catmull_rom_bezier_pair(p0, p1, p2, p3, graph_top, graph_bottom);
                            let seg = D2D1_BEZIER_SEGMENT {
                                point1: D2D_POINT_2F { x: c1x, y: c1y },
                                point2: D2D_POINT_2F { x: c2x, y: c2y },
                                point3: D2D_POINT_2F { x: p2.0, y: p2.1 },
                            };
                            s_sink.AddBezier(&seg);
                            a_sink.AddBezier(&seg);
                        }

                        let last = pts[n - 1];
                        a_sink.AddLine(D2D_POINT_2F {
                            x: last.0,
                            y: graph_bottom,
                        });
                        s_sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        a_sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = s_sink.Close();
                        let _ = a_sink.Close();

                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: to_d2d_color(accent, opacity * 0.30),
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: to_d2d_color(accent, 0.0),
                            },
                        ];
                        if let Ok(stop_col) = ID2D1RenderTarget::CreateGradientStopCollection(
                            &self.d2d_context,
                            &stops,
                            D2D1_GAMMA_2_2,
                            D2D1_EXTEND_MODE_CLAMP,
                        ) {
                            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: D2D_POINT_2F {
                                    x: graph_x,
                                    y: graph_top,
                                },
                                endPoint: D2D_POINT_2F {
                                    x: graph_x,
                                    y: graph_bottom,
                                },
                            };
                            if let Ok(grad) =
                                self.d2d_context
                                    .CreateLinearGradientBrush(&props, None, &stop_col)
                            {
                                self.d2d_context.FillGeometry(&area_path, &grad, None);
                            }
                        }

                        self.dot_brush
                            .SetColor(&to_d2d_color(accent, opacity * 0.95));
                        self.d2d_context
                            .DrawGeometry(&stroke_path, &self.dot_brush, 1.4, None);
                    }
                }

                self.d2d_context.PopAxisAlignedClip();

                let axis_top = rect.y + rect.height - 13.0;
                let axis_bot = rect.y + rect.height - 1.0;
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, opacity * 0.72));
                for (lbl, lx, rx) in [
                    ("30s", graph_x, graph_x + 30.0),
                    (
                        "15s",
                        graph_x + graph_w * 0.5 - 15.0,
                        graph_x + graph_w * 0.5 + 15.0,
                    ),
                    ("now", graph_x + graph_w - 30.0, graph_x + graph_w),
                ] {
                    let lw: Vec<u16> = lbl.encode_utf16().collect();
                    let ar = D2D_RECT_F {
                        left: lx,
                        top: axis_top,
                        right: rx,
                        bottom: axis_bot,
                    };
                    self.d2d_context.DrawText(
                        &lw,
                        &self.small_center_format,
                        &ar,
                        &self.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
        }
    }

    unsafe fn draw_expanded_links(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let header = if snapshot.links.is_empty() {
            "Browser Links".to_string()
        } else {
            format!("Browser Links ({})", snapshot.links.len())
        };
        let header_w: Vec<u16> = header.encode_utf16().collect();
        let header_r = D2D_RECT_F {
            left: pill.x + 16.0,
            top: pill.y + 34.0,
            right: pill.x + pill.width - 104.0,
            bottom: pill.y + 52.0,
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
            self.draw_button(
                ControlId::LinkAdd,
                RectF::new(pill.x + pill.width - 88.0, pill.y + 34.0, 72.0, 18.0),
                6.0,
                "+ Add Link",
                true,
                snapshot.content_opacity,
                theme,
                UiAction::OpenAddLinkDialog,
                false,
                hits,
            );
        }

        if snapshot.links.is_empty() {
            let empty_w: Vec<u16> = "Click + Add Link to bind a URL to Chrome, Opera, Brave..."
                .encode_utf16()
                .collect();
            let empty_r = D2D_RECT_F {
                left: pill.x + 16.0,
                top: pill.y + 64.0,
                right: pill.x + pill.width - 16.0,
                bottom: pill.y + 92.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity * 0.65));
                self.d2d_context.DrawText(
                    &empty_w,
                    &self.subtitle_format,
                    &empty_r,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            return;
        }

        let gap = 10.0;
        let card_w = ((pill.width - 28.0 - gap) * 0.5).floor().max(120.0);
        let card_h = 28.0;
        let left_x = pill.x + 14.0;
        let right_x = left_x + card_w + gap;
        let row0_y = pill.y + 57.0;
        let row1_y = pill.y + 90.0;

        for (idx, link) in snapshot.links.iter().take(4).enumerate() {
            let col = idx % 2;
            let row = idx / 2;
            let x = if col == 0 { left_x } else { right_x };
            let y = if row == 0 { row0_y } else { row1_y };
            let tile_rect = RectF::new(x, y, card_w, card_h);

            let tile_id = ControlId::LinkTile(idx);
            let del_id = ControlId::LinkDelete(idx);
            let tile_hovered = hits.hovered == Some(tile_id) || hits.hovered == Some(del_id);
            let tile_pressed = hits.pressed == Some(tile_id);
            let accent = browser_accent_color(&link.browser_name, &link.accent, theme.accent);

            let bg_color = if tile_pressed {
                accent
            } else if tile_hovered {
                RgbaColor {
                    r: (theme.surface.r + 0.12).min(1.0),
                    g: (theme.surface.g + 0.12).min(1.0),
                    b: (theme.surface.b + 0.14).min(1.0),
                    a: theme.surface.a,
                }
            } else {
                theme.surface
            };

            let card_bg = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x,
                    top: y,
                    right: x + card_w,
                    bottom: y + card_h,
                },
                radiusX: 7.0,
                radiusY: 7.0,
            };

            let tag = short_browser_tag(&link.browser_name);
            let domain = domain_subtitle(&link.url);
            let text = if link.label.is_empty() {
                domain
            } else {
                format!("{} · {}", link.label, tag)
            };
            let text_w: Vec<u16> = text.encode_utf16().collect();
            let text_color = if tile_pressed {
                theme.background
            } else {
                theme.text
            };
            let tr = D2D_RECT_F {
                left: x + 28.0,
                top: y,
                right: x + card_w - 22.0,
                bottom: y + card_h,
            };

            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(bg_color, snapshot.content_opacity * 0.95));
                self.d2d_context
                    .FillRoundedRectangle(&card_bg, &self.dot_brush);

                if let Some(Some(bmp)) = self.icon_cache.get(&format!("exe:{}", link.browser_exe)) {
                    self.draw_rounded_bitmap(
                        bmp,
                        RectF::new(x + 7.0, y + card_h * 0.5 - 8.5, 17.0, 17.0),
                        4.0,
                        snapshot.content_opacity,
                    );
                } else {
                    self.text_brush
                        .SetColor(&to_d2d_color(accent, snapshot.content_opacity));
                    draw_vector_icon(
                        &self.d2d_context,
                        &self.text_brush,
                        VectorIcon::Globe,
                        x + 15.0,
                        y + card_h * 0.5,
                        13.0,
                    );
                }

                self.text_brush
                    .SetColor(&to_d2d_color(text_color, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &text_w,
                    &self.subtitle_format,
                    &tr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            hits.push(HitRegion {
                id: tile_id,
                rect: tile_rect,
                cursor: CursorKind::Pointer,
                action: UiAction::OpenLink(idx),
                draggable: false,
                slider: false,
            });

            if tile_hovered {
                unsafe {
                    self.draw_button(
                        del_id,
                        RectF::new(x + card_w - 19.0, y + 4.0, 15.0, 17.0),
                        4.0,
                        "x",
                        false,
                        snapshot.content_opacity,
                        theme,
                        UiAction::DeleteLink(idx),
                        false,
                        hits,
                    );
                }
            }
        }
    }

    unsafe fn draw_alert_countdown_chrome(
        &self,
        pill: PillRect,
        pending_count: usize,
        progress: Option<f32>,
        accent: RgbaColor,
        opacity: f32,
        theme: &ThemeConfig,
        badge_right_x: f32,
    ) {
        if pending_count > 0 {
            let bw = 24.0;
            let badge = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: badge_right_x - bw,
                    top: pill.y + 18.0,
                    right: badge_right_x,
                    bottom: pill.y + 34.0,
                },
                radiusX: 7.0,
                radiusY: 7.0,
            };
            let label = format!("+{pending_count}");
            let lw: Vec<u16> = label.encode_utf16().collect();
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.surface, opacity * 0.95));
                self.d2d_context.FillRoundedRectangle(&badge, &self.dot_brush);
                self.text_brush
                    .SetColor(&to_d2d_color(accent, opacity));
                self.d2d_context.DrawText(
                    &lw,
                    &self.small_center_format,
                    &badge.rect,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        if let Some(p) = progress {
            let ratio = p.clamp(0.0, 1.0);
            let bar_w = (pill.width - 40.0).max(20.0);
            let bar_left = pill.x + 20.0;
            let bar_top = pill.y + pill.height - 4.5;
            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_left,
                    top: bar_top,
                    right: bar_left + bar_w,
                    bottom: bar_top + 2.5,
                },
                radiusX: 1.25,
                radiusY: 1.25,
            };
            let fill = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_left,
                    top: bar_top,
                    right: bar_left + bar_w * ratio,
                    bottom: bar_top + 2.5,
                },
                radiusX: 1.25,
                radiusY: 1.25,
            };
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.surface, opacity * 0.7));
                self.d2d_context.FillRoundedRectangle(&track, &self.dot_brush);
                if ratio > 0.01 {
                    self.dot_brush
                        .SetColor(&to_d2d_color(accent, opacity * 0.92));
                    self.d2d_context.FillRoundedRectangle(&fill, &self.dot_brush);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_notification_pill(
        &self,
        pill: PillRect,
        notif: &NotificationPill,
        pending_count: usize,
        progress: Option<f32>,
        opacity: f32,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let icon_rect = RectF::new(pill.x + 12.0, pill.y + 12.0, 28.0, 28.0);
        let cached_ico = self
            .icon_cache
            .get(&format!("notif:{}", notif.id))
            .and_then(|o| o.as_ref());
        unsafe {
            if let Some(bmp) = cached_ico {
                self.draw_rounded_bitmap(bmp, icon_rect, 7.0, opacity);
            } else {
                let ibg = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: icon_rect.x,
                        top: icon_rect.y,
                        right: icon_rect.x + icon_rect.width,
                        bottom: icon_rect.y + icon_rect.height,
                    },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.surface, opacity));
                self.d2d_context.FillRoundedRectangle(&ibg, &self.dot_brush);
                self.text_brush
                    .SetColor(&to_d2d_color(theme.accent, opacity));
                draw_vector_icon(
                    &self.d2d_context,
                    &self.text_brush,
                    VectorIcon::Bell,
                    icon_rect.x + 14.0,
                    icon_rect.y + 14.0,
                    15.0,
                );
            }
        }

        let badge_reserve = if pending_count > 0 { 28.0 } else { 0.0 };
        let header = format!("{} — {}", notif.app, notif.title);
        let hw: Vec<u16> = header.encode_utf16().collect();
        let bw: Vec<u16> = notif.body.encode_utf16().collect();
        let right_edge = pill.x + pill.width - 38.0 - badge_reserve;
        let hr = D2D_RECT_F {
            left: pill.x + 48.0,
            top: pill.y + 7.0,
            right: right_edge,
            bottom: pill.y + 25.0,
        };
        let br = D2D_RECT_F {
            left: pill.x + 48.0,
            top: pill.y + 25.0,
            right: right_edge,
            bottom: pill.y + 45.0,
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

        hits.push(HitRegion {
            id: ControlId::NotificationBody,
            rect: RectF::new(pill.x + 8.0, pill.y + 4.0, pill.width - 48.0, pill.height - 8.0),
            cursor: CursorKind::Pointer,
            action: UiAction::NotificationActivate,
            draggable: false,
            slider: false,
        });

        unsafe {
            self.draw_alert_countdown_chrome(
                pill,
                pending_count,
                progress,
                theme.accent,
                opacity,
                theme,
                pill.x + pill.width - 36.0,
            );
            self.draw_button(
                ControlId::NotificationDismiss,
                RectF::new(pill.x + pill.width - 32.0, pill.y + 15.0, 22.0, 22.0),
                6.0,
                "×",
                false,
                opacity,
                theme,
                UiAction::NotificationDismiss,
                false,
                hits,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_todo_due_pill(
        &self,
        pill: PillRect,
        todo_id: u64,
        title: &str,
        due_label: &str,
        pending_count: usize,
        progress: Option<f32>,
        opacity: f32,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let amber = RgbaColor::from_rgb_u8(0xF5, 0x9E, 0x0B);
        let ibg = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pill.x + 12.0,
                top: pill.y + 12.0,
                right: pill.x + 40.0,
                bottom: pill.y + 40.0,
            },
            radiusX: 8.0,
            radiusY: 8.0,
        };
        let header = format!("Task Due: {title}");
        let sub = if due_label.is_empty() {
            "Due now".to_string()
        } else {
            format!("Scheduled {due_label}")
        };
        let hw: Vec<u16> = header.encode_utf16().collect();
        let sw: Vec<u16> = sub.encode_utf16().collect();
        let hr = D2D_RECT_F {
            left: pill.x + 48.0,
            top: pill.y + 7.0,
            right: pill.x + pill.width - 108.0,
            bottom: pill.y + 25.0,
        };
        let sr = D2D_RECT_F {
            left: pill.x + 48.0,
            top: pill.y + 25.0,
            right: pill.x + pill.width - 108.0,
            bottom: pill.y + 44.0,
        };
        unsafe {
            self.dot_brush
                .SetColor(&to_d2d_color(amber, opacity * 0.22));
            self.d2d_context.FillRoundedRectangle(&ibg, &self.dot_brush);
            self.text_brush.SetColor(&to_d2d_color(amber, opacity));
            draw_vector_icon(
                &self.d2d_context,
                &self.text_brush,
                VectorIcon::Timer,
                pill.x + 26.0,
                pill.y + 26.0,
                15.0,
            );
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
                .SetColor(&to_d2d_color(theme.text_muted, opacity));
            self.d2d_context.DrawText(
                &sw,
                &self.subtitle_format,
                &sr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            self.draw_button(
                ControlId::TodoAlertDone(todo_id),
                RectF::new(pill.x + pill.width - 102.0, pill.y + 15.0, 44.0, 22.0),
                6.0,
                "Done",
                true,
                opacity,
                theme,
                UiAction::TodoDoneFromAlert(todo_id),
                false,
                hits,
            );
            self.draw_button(
                ControlId::TodoAlertSnooze(todo_id),
                RectF::new(pill.x + pill.width - 54.0, pill.y + 15.0, 44.0, 22.0),
                6.0,
                "+10m",
                false,
                opacity,
                theme,
                UiAction::TodoSnoozeFromAlert(todo_id),
                false,
                hits,
            );
            self.draw_alert_countdown_chrome(
                pill,
                pending_count,
                progress,
                amber,
                opacity,
                theme,
                pill.x + pill.width - 106.0,
            );
        }
    }
}

fn decode_wic_bitmap_and_accent(
    wic: &IWICImagingFactory,
    ctx: &ID2D1DeviceContext,
    raw: &[u8],
) -> Option<(ID2D1Bitmap1, Option<RgbaColor>)> {
    unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(raw).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converted: IWICBitmapSource =
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame).ok()?;

        let mut w = 0u32;
        let mut h = 0u32;
        let accent = if converted.GetSize(&mut w, &mut h).is_ok()
            && w > 0
            && h > 0
            && w <= 2048
            && h <= 2048
        {
            let stride = w * 4;
            let mut buf = vec![0u8; (stride * h) as usize];
            if converted
                .CopyPixels(std::ptr::null(), stride, &mut buf)
                .is_ok()
            {
                extract_dominant_accent(&buf)
            } else {
                None
            }
        } else {
            None
        };

        let bmp = ctx.CreateBitmapFromWicBitmap(&converted, None).ok()?;
        Some((bmp, accent))
    }
}

fn create_d2d_bitmap_from_bgra(
    ctx: &ID2D1DeviceContext,
    width: u32,
    height: u32,
    bgra: &[u8],
) -> Option<ID2D1Bitmap1> {
    if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
        return None;
    }
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: ManuallyDrop::new(None),
    };
    let size = D2D_SIZE_U { width, height };
    unsafe {
        ctx.CreateBitmap(size, Some(bgra.as_ptr() as *const _), width * 4, &props)
            .ok()
    }
}

pub fn extract_dominant_accent(bgra_pixels: &[u8]) -> Option<RgbaColor> {
    if bgra_pixels.len() < 4 {
        return None;
    }
    let pixel_count = bgra_pixels.len() / 4;
    let step = (pixel_count / 256).max(1);

    let mut best_score = 0.0_f32;
    let mut best_rgb = None;

    for idx in (0..pixel_count).step_by(step) {
        let off = idx * 4;
        let b = bgra_pixels[off] as f32 / 255.0;
        let g = bgra_pixels[off + 1] as f32 / 255.0;
        let r = bgra_pixels[off + 2] as f32 / 255.0;
        let a = bgra_pixels[off + 3] as f32 / 255.0;
        if a < 0.5 {
            continue;
        }
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let chroma = max_c - min_c;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if luma < 0.12 {
            continue;
        }
        let sat = if max_c > 0.01 { chroma / max_c } else { 0.0 };
        let score = sat * chroma + luma * 0.15;
        if score > best_score {
            best_score = score;
            best_rgb = Some((r, g, b, luma));
        }
    }

    let (r, g, b, luma) = best_rgb?;
    let boost = if luma < 0.45 { (0.45 / luma).min(1.6) } else { 1.0 };
    Some(RgbaColor {
        r: (r * boost).clamp(0.0, 1.0),
        g: (g * boost).clamp(0.0, 1.0),
        b: (b * boost).clamp(0.0, 1.0),
        a: 1.0,
    })
}

unsafe fn configure_ellipsis_trimming(factory: &IDWriteFactory, fmt: &IDWriteTextFormat) {
    unsafe {
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        if let Ok(sign) = factory.CreateEllipsisTrimmingSign(fmt) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let inline_obj: Option<&IDWriteInlineObject> = Some(&sign);
            let _ = fmt.SetTrimming(&trimming, inline_obj);
        }
    }
}

fn create_layered_surface(
    ctx: &ID2D1DeviceContext,
    width_px: u32,
    height_px: u32,
    dpi: f32,
) -> Result<LayeredSurface> {
    let width_px = width_px.max(1);
    let height_px = height_px.max(1);
    let size = D2D_SIZE_U {
        width: width_px,
        height: height_px,
    };
    let target_props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        colorContext: ManuallyDrop::new(None),
    };
    let staging_props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        colorContext: ManuallyDrop::new(None),
    };
    let target_bitmap = unsafe { ctx.CreateBitmap(size, None, 0, &target_props)? };
    let staging_bitmap = unsafe { ctx.CreateBitmap(size, None, 0, &staging_props)? };

    let screen_dc = unsafe { GetDC(None) };
    let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
    unsafe {
        let _ = ReleaseDC(None, screen_dc);
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width_px as i32,
            biHeight: -(height_px as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let dib_bitmap = unsafe {
        match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
            Ok(bmp) => bmp,
            Err(err) => {
                let _ = DeleteDC(mem_dc);
                return Err(err);
            }
        }
    };
    if bits_ptr.is_null() {
        unsafe {
            let _ = DeleteDC(mem_dc);
            let _ = DeleteObject(dib_bitmap);
        }
        return Err(windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY));
    }
    let old_obj = unsafe { SelectObject(mem_dc, dib_bitmap) };

    Ok(LayeredSurface {
        target_bitmap,
        staging_bitmap,
        mem_dc,
        dib_bitmap,
        old_obj,
        dib_bits: bits_ptr as *mut u8,
        width_px,
        height_px,
    })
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

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn lerp_color(a: RgbaColor, b: RgbaColor, t: f32) -> RgbaColor {
    let t = t.clamp(0.0, 1.0);
    RgbaColor {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn scale_rect_centered(rect: RectF, factor: f32) -> RectF {
    let nw = rect.width * factor;
    let nh = rect.height * factor;
    RectF::new(
        rect.x + (rect.width - nw) * 0.5,
        rect.y + (rect.height - nh) * 0.5,
        nw,
        nh,
    )
}

impl Renderer {
    unsafe fn draw_media_cover(
        &self,
        rect: RectF,
        radius: f32,
        opacity: f32,
        theme: &ThemeConfig,
    ) {
        if let Some(ref bmp) = self.album_bitmap {
            unsafe {
                self.draw_rounded_bitmap(bmp, rect, radius, opacity);
            }
        } else {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.x,
                    top: rect.y,
                    right: rect.x + rect.width,
                    bottom: rect.y + rect.height,
                },
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.card_surface, opacity));
                self.d2d_context.FillRoundedRectangle(&rr, &self.dot_brush);
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, opacity * 0.78));
                draw_vector_icon(
                    &self.d2d_context,
                    &self.text_brush,
                    VectorIcon::MusicNote,
                    rect.x + rect.width * 0.5,
                    rect.y + rect.height * 0.5,
                    (rect.width * 0.44).clamp(10.0, 24.0),
                );
                self.dot_brush.SetColor(&D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.14 * opacity,
                });
                self.d2d_context
                    .DrawRoundedRectangle(&rr, &self.dot_brush, 1.0, None);
            }
        }
    }

    unsafe fn draw_rounded_bitmap(
        &self,
        bmp: &ID2D1Bitmap1,
        rect: RectF,
        radius: f32,
        opacity: f32,
    ) {
        if rect.width <= 1.0 || rect.height <= 1.0 || opacity <= 0.01 {
            return;
        }
        let bmp_size = unsafe { bmp.GetSize() };
        if bmp_size.width <= 0.0 || bmp_size.height <= 0.0 {
            return;
        }
        let cover_scale = (rect.width / bmp_size.width).max(rect.height / bmp_size.height);
        let scaled_w = bmp_size.width * cover_scale;
        let scaled_h = bmp_size.height * cover_scale;
        let tx = rect.x + (rect.width - scaled_w) * 0.5;
        let ty = rect.y + (rect.height - scaled_h) * 0.5;

        let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
        };
        let common_props = D2D1_BRUSH_PROPERTIES {
            opacity,
            transform: Matrix3x2 {
                M11: cover_scale,
                M12: 0.0,
                M21: 0.0,
                M22: cover_scale,
                M31: tx,
                M32: ty,
            },
        };

        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x,
                top: rect.y,
                right: rect.x + rect.width,
                bottom: rect.y + rect.height,
            },
            radiusX: radius,
            radiusY: radius,
        };
        if let Ok(base_bmp) = bmp.cast::<ID2D1Bitmap>() {
            if let Ok(brush) = unsafe {
                self.d2d_context.CreateBitmapBrush(
                    Some(&base_bmp),
                    Some(&brush_props),
                    Some(&common_props),
                )
            } {
                unsafe {
                    self.d2d_context.FillRoundedRectangle(&rr, &brush);
                }
            }
        }
        unsafe {
            self.dot_brush.SetColor(&D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.14 * opacity,
            });
            self.d2d_context
                .DrawRoundedRectangle(&rr, &self.dot_brush, 1.0, None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_media_transport_button(
        &self,
        id: ControlId,
        rect: RectF,
        glyph: TransportGlyph,
        active_highlight: bool,
        media_accent: RgbaColor,
        opacity: f32,
        theme: &ThemeConfig,
        action: UiAction,
        hits: &mut HitRegistry,
    ) {
        let is_pressed = hits.pressed == Some(id);
        let is_hovered = hits.hovered == Some(id);
        let visual_rect = if is_pressed {
            scale_rect_centered(rect, 0.94)
        } else {
            rect
        };

        let bg = if active_highlight || is_pressed {
            media_accent
        } else if is_hovered {
            RgbaColor {
                r: (theme.surface.r + 0.16).min(1.0),
                g: (theme.surface.g + 0.16).min(1.0),
                b: (theme.surface.b + 0.18).min(1.0),
                a: theme.surface.a,
            }
        } else {
            theme.surface
        };
        let fg = if active_highlight || is_pressed {
            theme.background
        } else {
            theme.text
        };

        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: visual_rect.x,
                top: visual_rect.y,
                right: visual_rect.x + visual_rect.width,
                bottom: visual_rect.y + visual_rect.height,
            },
            radiusX: 7.0,
            radiusY: 7.0,
        };
        let cx = visual_rect.x + visual_rect.width * 0.5;
        let cy = visual_rect.y + visual_rect.height * 0.5;

        unsafe {
            self.dot_brush.SetColor(&to_d2d_color(bg, opacity));
            self.d2d_context.FillRoundedRectangle(&rr, &self.dot_brush);
            self.dot_brush.SetColor(&to_d2d_color(fg, opacity));

            match glyph {
                TransportGlyph::Pause => {
                    let b1 = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 4.0,
                            top: cy - 5.0,
                            right: cx - 1.5,
                            bottom: cy + 5.0,
                        },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    };
                    let b2 = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx + 1.5,
                            top: cy - 5.0,
                            right: cx + 4.0,
                            bottom: cy + 5.0,
                        },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    };
                    self.d2d_context.FillRoundedRectangle(&b1, &self.dot_brush);
                    self.d2d_context.FillRoundedRectangle(&b2, &self.dot_brush);
                }
                TransportGlyph::Play => {
                    if let Ok(path) = self.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = path.Open() {
                            sink.BeginFigure(
                                D2D_POINT_2F { x: cx - 3.5, y: cy - 5.5 },
                                D2D1_FIGURE_BEGIN_FILLED,
                            );
                            sink.AddLine(D2D_POINT_2F { x: cx + 5.0, y: cy });
                            sink.AddLine(D2D_POINT_2F { x: cx - 3.5, y: cy + 5.5 });
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            self.d2d_context.FillGeometry(&path, &self.dot_brush, None);
                        }
                    }
                }
                TransportGlyph::Previous => {
                    let bar = D2D_RECT_F {
                        left: cx - 5.0,
                        top: cy - 4.5,
                        right: cx - 3.3,
                        bottom: cy + 4.5,
                    };
                    self.d2d_context.FillRectangle(&bar, &self.dot_brush);
                    if let Ok(path) = self.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = path.Open() {
                            sink.BeginFigure(
                                D2D_POINT_2F { x: cx - 2.0, y: cy },
                                D2D1_FIGURE_BEGIN_FILLED,
                            );
                            sink.AddLine(D2D_POINT_2F { x: cx + 4.5, y: cy - 4.5 });
                            sink.AddLine(D2D_POINT_2F { x: cx + 4.5, y: cy + 4.5 });
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            self.d2d_context.FillGeometry(&path, &self.dot_brush, None);
                        }
                    }
                }
                TransportGlyph::Next => {
                    let bar = D2D_RECT_F {
                        left: cx + 3.3,
                        top: cy - 4.5,
                        right: cx + 5.0,
                        bottom: cy + 4.5,
                    };
                    self.d2d_context.FillRectangle(&bar, &self.dot_brush);
                    if let Ok(path) = self.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = path.Open() {
                            sink.BeginFigure(
                                D2D_POINT_2F { x: cx + 2.0, y: cy },
                                D2D1_FIGURE_BEGIN_FILLED,
                            );
                            sink.AddLine(D2D_POINT_2F { x: cx - 4.5, y: cy - 4.5 });
                            sink.AddLine(D2D_POINT_2F { x: cx - 4.5, y: cy + 4.5 });
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            self.d2d_context.FillGeometry(&path, &self.dot_brush, None);
                        }
                    }
                }
            }
        }

        hits.push(HitRegion {
            id,
            rect,
            cursor: CursorKind::Pointer,
            action,
            draggable: false,
            slider: false,
        });
    }

    unsafe fn draw_stacked_cards_icon(&self, cx: f32, cy: f32, color: RgbaColor, opacity: f32) {
        let back = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - 9.0,
                top: cy - 8.0,
                right: cx + 4.0,
                bottom: cy + 4.0,
            },
            radiusX: 2.5,
            radiusY: 2.5,
        };
        let front = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - 4.0,
                top: cy - 4.0,
                right: cx + 9.0,
                bottom: cy + 8.0,
            },
            radiusX: 2.5,
            radiusY: 2.5,
        };
        unsafe {
            self.dot_brush.SetColor(&to_d2d_color(color, opacity * 0.55));
            self.d2d_context
                .DrawRoundedRectangle(&back, &self.dot_brush, 1.3, None);
            self.dot_brush.SetColor(&to_d2d_color(color, opacity));
            self.d2d_context
                .DrawRoundedRectangle(&front, &self.dot_brush, 1.4, None);
        }
    }

    unsafe fn draw_media_source_badge(
        &self,
        badge_rect: RectF,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let (src_label, src_color) = short_source_badge(&snapshot.media_source_app);
        let cached_bmp = self
            .icon_cache
            .get(&format!("media:{}", snapshot.media_source_app))
            .and_then(|opt| opt.as_ref());

        if snapshot.media_session_count > 1 {
            let label = format!(
                "{src_label} {}/{}",
                snapshot.media_session_index + 1,
                snapshot.media_session_count
            );
            unsafe {
                self.draw_button_with_icon(
                    ControlId::MediaSessionSwitch,
                    badge_rect,
                    8.5,
                    cached_bmp.is_none().then_some(VectorIcon::MusicNote),
                    &label,
                    false,
                    snapshot.content_opacity,
                    theme,
                    UiAction::MediaCycleSession,
                    false,
                    hits,
                );
                if let Some(bmp) = cached_bmp {
                    self.draw_rounded_bitmap(
                        bmp,
                        RectF::new(badge_rect.x + 4.0, badge_rect.y + 3.0, 11.0, 11.0),
                        3.0,
                        snapshot.content_opacity,
                    );
                }
            }
        } else {
            let bg = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: badge_rect.x,
                    top: badge_rect.y,
                    right: badge_rect.x + badge_rect.width,
                    bottom: badge_rect.y + badge_rect.height,
                },
                radiusX: 8.5,
                radiusY: 8.5,
            };
            let clip_r = D2D_RECT_F {
                left: badge_rect.x + 17.0,
                top: badge_rect.y,
                right: (badge_rect.x + badge_rect.width - 4.0).max(badge_rect.x + 18.0),
                bottom: badge_rect.y + badge_rect.height,
            };
            let sw: Vec<u16> = src_label.encode_utf16().collect();
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(src_color, snapshot.content_opacity * 0.22));
                self.d2d_context.FillRoundedRectangle(&bg, &self.dot_brush);
                if let Some(bmp) = cached_bmp {
                    self.draw_rounded_bitmap(
                        bmp,
                        RectF::new(badge_rect.x + 4.0, badge_rect.y + 3.0, 11.0, 11.0),
                        3.0,
                        snapshot.content_opacity,
                    );
                } else {
                    self.text_brush
                        .SetColor(&to_d2d_color(src_color, snapshot.content_opacity));
                    draw_vector_icon(
                        &self.d2d_context,
                        &self.text_brush,
                        VectorIcon::MusicNote,
                        badge_rect.x + 10.0,
                        badge_rect.y + badge_rect.height * 0.5,
                        9.0,
                    );
                }
                self.d2d_context
                    .PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                self.text_brush
                    .SetColor(&to_d2d_color(src_color, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &sw,
                    &self.small_center_format,
                    &clip_r,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.d2d_context.PopAxisAlignedClip();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_media_playbar(
        &self,
        seek_rect: RectF,
        position_ratio: f32,
        hover_t: f32,
        accent: RgbaColor,
        opacity: f32,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let seek_active = hits.hovered == Some(ControlId::MediaSeekBar)
            || hits.captured == Some(ControlId::MediaSeekBar);
        let t = if seek_active {
            hover_t.max(0.85)
        } else {
            hover_t
        }
        .clamp(0.0, 1.0);
        let track_h = lerp(3.5, 6.0, t);
        let track_cy = seek_rect.y + seek_rect.height * 0.5;
        let track_top = track_cy - track_h * 0.5;
        let track_rad = track_h * 0.5;

        let seek_track = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: seek_rect.x,
                top: track_top,
                right: seek_rect.x + seek_rect.width,
                bottom: track_top + track_h,
            },
            radiusX: track_rad,
            radiusY: track_rad,
        };
        let ratio = position_ratio.clamp(0.0, 1.0);
        let fill_w = (seek_rect.width * ratio).max(if ratio > 0.005 { track_h } else { 0.0 });
        let seek_fill = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: seek_rect.x,
                top: track_top,
                right: seek_rect.x + fill_w,
                bottom: track_top + track_h,
            },
            radiusX: track_rad,
            radiusY: track_rad,
        };

        unsafe {
            self.dot_brush
                .SetColor(&to_d2d_color(theme.surface, opacity * 0.95));
            self.d2d_context
                .FillRoundedRectangle(&seek_track, &self.dot_brush);
            if fill_w > 0.5 {
                self.dot_brush.SetColor(&to_d2d_color(accent, opacity));
                self.d2d_context
                    .FillRoundedRectangle(&seek_fill, &self.dot_brush);
            }
            if t > 0.05 {
                let thumb_cx = seek_rect.x + seek_rect.width * ratio;
                let glow_r = lerp(4.0, 8.5, t);
                let thumb_r = lerp(2.5, 5.0, t);
                let glow = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: thumb_cx - glow_r,
                        top: track_cy - glow_r,
                        right: thumb_cx + glow_r,
                        bottom: track_cy + glow_r,
                    },
                    radiusX: glow_r,
                    radiusY: glow_r,
                };
                let thumb = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: thumb_cx - thumb_r,
                        top: track_cy - thumb_r,
                        right: thumb_cx + thumb_r,
                        bottom: track_cy + thumb_r,
                    },
                    radiusX: thumb_r,
                    radiusY: thumb_r,
                };
                self.dot_brush
                    .SetColor(&to_d2d_color(accent, opacity * 0.36 * t));
                self.d2d_context.FillRoundedRectangle(&glow, &self.dot_brush);
                self.dot_brush
                    .SetColor(&to_d2d_color(theme.text, opacity * t));
                self.d2d_context.FillRoundedRectangle(&thumb, &self.dot_brush);
            }
        }
        hits.push(HitRegion {
            id: ControlId::MediaSeekBar,
            rect: seek_rect,
            cursor: CursorKind::Pointer,
            action: UiAction::MediaSeekRatio(ratio),
            draggable: false,
            slider: true,
        });
    }

    unsafe fn draw_bento_card_shell(&self, rect: RectF, opacity: f32, theme: &ThemeConfig) {
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x,
                top: rect.y,
                right: rect.x + rect.width,
                bottom: rect.y + rect.height,
            },
            radiusX: 14.0,
            radiusY: 14.0,
        };
        unsafe {
            self.dot_brush
                .SetColor(&to_d2d_color(theme.card_surface, opacity * 0.98));
            self.d2d_context.FillRoundedRectangle(&rr, &self.dot_brush);
            self.dot_brush
                .SetColor(&to_d2d_color(theme.border, opacity));
            self.d2d_context
                .DrawRoundedRectangle(&rr, &self.dot_brush, 1.0, None);
        }
    }

    unsafe fn draw_expanded_dashboard(
        &self,
        pill: PillRect,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let grid = compute_bento_layout(pill, 34.0);
        unsafe {
            self.draw_bento_card_shell(grid.top_left, snapshot.content_opacity, theme);
            self.draw_bento_card_shell(grid.top_right, snapshot.content_opacity, theme);
            self.draw_bento_card_shell(grid.bottom_left, snapshot.content_opacity, theme);
            self.draw_bento_card_shell(grid.bottom_right, snapshot.content_opacity, theme);

            self.draw_dashboard_media_card(grid.top_left, snapshot, theme, hits);
            self.draw_dashboard_quick_card(grid.top_right, snapshot, theme, hits);
            self.draw_dashboard_calendar_card(grid.bottom_left, snapshot, theme, hits);
            self.draw_dashboard_weather_card(grid.bottom_right, snapshot, theme, hits);
        }
    }

    unsafe fn draw_dashboard_media_card(
        &self,
        card: RectF,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let media_accent = self.lerped_media_accent(theme);
        let art_sz = 58.0;
        let art_rect = RectF::new(card.x + 12.0, card.y + 12.0, art_sz, art_sz);

        // Ambient soft cover tint halo behind rounded album cover
        let halo = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: art_rect.x - 4.0,
                top: art_rect.y - 3.0,
                right: art_rect.x + art_rect.width + 4.0,
                bottom: art_rect.y + art_rect.height + 5.0,
            },
            radiusX: 16.0,
            radiusY: 16.0,
        };
        unsafe {
            self.dot_brush
                .SetColor(&to_d2d_color(media_accent, snapshot.content_opacity * 0.18));
            self.d2d_context.FillRoundedRectangle(&halo, &self.dot_brush);
        }

        let tt = self.track_transition_t();
        if tt < 1.0 {
            let out_scale = 1.0 - tt * 0.08;
            let in_scale = 0.92 + tt * 0.08;
            if let Some(ref prev_bmp) = self.prev_bitmap {
                unsafe {
                    self.draw_rounded_bitmap(
                        prev_bmp,
                        scale_rect_centered(art_rect, out_scale),
                        12.0 * out_scale,
                        (1.0 - tt) * snapshot.content_opacity,
                    );
                }
            }
            unsafe {
                self.draw_media_cover(
                    scale_rect_centered(art_rect, in_scale),
                    12.0 * in_scale,
                    tt * snapshot.content_opacity,
                    theme,
                );
            }
        } else {
            unsafe {
                self.draw_media_cover(art_rect, 12.0, snapshot.content_opacity, theme);
            }
        }

        let badge_w = if snapshot.media_session_count > 1 {
            84.0
        } else {
            68.0
        };
        let badge_rect = RectF::new(
            card.x + card.width - badge_w - 10.0,
            card.y + 10.0,
            badge_w,
            17.0,
        );
        let text_left = art_rect.x + art_sz + 10.0;
        let text_right = (badge_rect.x - 6.0).max(text_left + 24.0);

        unsafe {
            self.draw_media_source_badge(badge_rect, snapshot, theme, hits);
        }

        if tt < 1.0 && !self.prev_title.is_empty() {
            let out_alpha = (1.0 - tt) * snapshot.content_opacity;
            let slide = -tt * 5.0;
            let pw: Vec<u16> = self.prev_title.encode_utf16().collect();
            let aw: Vec<u16> = self.prev_artist.encode_utf16().collect();
            let tr = D2D_RECT_F {
                left: text_left,
                top: card.y + 10.0 + slide,
                right: text_right,
                bottom: card.y + 28.0 + slide,
            };
            let ar = D2D_RECT_F {
                left: text_left,
                top: card.y + 28.0 + slide,
                right: text_right,
                bottom: card.y + 44.0 + slide,
            };
            unsafe {
                self.text_brush.SetColor(&to_d2d_color(theme.text, out_alpha));
                self.d2d_context.DrawText(
                    &pw,
                    &self.title_format,
                    &tr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, out_alpha));
                self.d2d_context.DrawText(
                    &aw,
                    &self.subtitle_format,
                    &ar,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        let in_alpha = if tt < 1.0 { tt } else { 1.0 } * snapshot.content_opacity;
        let in_slide = (1.0 - tt) * 5.0;
        let title_str = if snapshot.title.is_empty() {
            "No Media Playing"
        } else {
            snapshot.title.as_str()
        };
        let artist_str = if snapshot.artist.is_empty() {
            "Play audio in any app to control"
        } else {
            snapshot.artist.as_str()
        };
        let title_w: Vec<u16> = title_str.encode_utf16().collect();
        let artist_w: Vec<u16> = artist_str.encode_utf16().collect();
        let tr = D2D_RECT_F {
            left: text_left,
            top: card.y + 10.0 + in_slide,
            right: text_right,
            bottom: card.y + 28.0 + in_slide,
        };
        let ar = D2D_RECT_F {
            left: text_left,
            top: card.y + 28.0 + in_slide,
            right: text_right,
            bottom: card.y + 44.0 + in_slide,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, in_alpha));
            self.d2d_context.DrawText(
                &title_w,
                &self.title_format,
                &tr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.text_brush
                .SetColor(&to_d2d_color(theme.text_muted, in_alpha));
            self.d2d_context.DrawText(
                &artist_w,
                &self.subtitle_format,
                &ar,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        let ctrl_cx = text_left + (card.x + card.width - 12.0 - text_left) * 0.5;
        let ctrl_y = card.y + 48.0;
        let play_glyph = if snapshot.playback == PlaybackState::Playing {
            TransportGlyph::Pause
        } else {
            TransportGlyph::Play
        };
        unsafe {
            self.draw_media_transport_button(
                ControlId::MediaPrev,
                RectF::new(ctrl_cx - 46.0, ctrl_y, 26.0, 22.0),
                TransportGlyph::Previous,
                false,
                media_accent,
                snapshot.content_opacity,
                theme,
                UiAction::MediaPrev,
                hits,
            );
            self.draw_media_transport_button(
                ControlId::MediaPlayPause,
                RectF::new(ctrl_cx - 14.0, ctrl_y - 1.0, 28.0, 24.0),
                play_glyph,
                true,
                media_accent,
                snapshot.content_opacity,
                theme,
                UiAction::MediaPlayPause,
                hits,
            );
            self.draw_media_transport_button(
                ControlId::MediaNext,
                RectF::new(ctrl_cx + 20.0, ctrl_y, 26.0, 22.0),
                TransportGlyph::Next,
                false,
                media_accent,
                snapshot.content_opacity,
                theme,
                UiAction::MediaNext,
                hits,
            );
        }

        let has_duration = !snapshot.media_duration_text.is_empty();
        let seek_y = card.y + card.height - 22.0;
        let seek_left = if has_duration {
            card.x + 48.0
        } else {
            card.x + 12.0
        };
        let seek_right = if has_duration {
            card.x + card.width - 48.0
        } else {
            card.x + card.width - 12.0
        };
        if has_duration {
            let ew: Vec<u16> = snapshot.media_elapsed_text.encode_utf16().collect();
            let dw: Vec<u16> = snapshot.media_duration_text.encode_utf16().collect();
            let er = D2D_RECT_F {
                left: card.x + 10.0,
                top: seek_y,
                right: seek_left - 4.0,
                bottom: seek_y + 14.0,
            };
            let dr = D2D_RECT_F {
                left: seek_right + 4.0,
                top: seek_y,
                right: card.x + card.width - 10.0,
                bottom: seek_y + 14.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &ew,
                    &self.small_center_format,
                    &er,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.d2d_context.DrawText(
                    &dw,
                    &self.small_center_format,
                    &dr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        let seek_rect = RectF::new(seek_left, seek_y, (seek_right - seek_left).max(20.0), 14.0);
        unsafe {
            self.draw_media_playbar(
                seek_rect,
                snapshot.media_position_ratio,
                snapshot.seek_bar_hover_t,
                media_accent,
                snapshot.content_opacity,
                theme,
                hits,
            );
        }
    }

    unsafe fn draw_dashboard_quick_card(
        &self,
        card: RectF,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let hw: Vec<u16> = "Quick Shelf & Links".encode_utf16().collect();
        let hr = D2D_RECT_F {
            left: card.x + 12.0,
            top: card.y + 8.0,
            right: card.x + card.width - 62.0,
            bottom: card.y + 24.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &hw,
                &self.title_format,
                &hr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.draw_button(
                ControlId::QuickShelfHeader,
                RectF::new(card.x + card.width - 56.0, card.y + 8.0, 46.0, 17.0),
                8.0,
                "Open",
                false,
                snapshot.content_opacity,
                theme,
                UiAction::SelectCard(CardKind::Shelf),
                false,
                hits,
            );
        }

        let shelf_n = snapshot.shelf.items.len();
        let link_n = snapshot.links.len();
        if shelf_n == 0 && link_n == 0 {
            let ew: Vec<u16> = "Copy, drop files, or add browser links"
                .encode_utf16()
                .collect();
            let er = D2D_RECT_F {
                left: card.x + 12.0,
                top: card.y + 42.0,
                right: card.x + card.width - 12.0,
                bottom: card.y + card.height - 16.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &ew,
                    &self.subtitle_format,
                    &er,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            return;
        }

        let gap = 7.0;
        let tile_w = ((card.width - 24.0 - gap) * 0.5).floor();
        let tile_h = ((card.height - 38.0 - gap) * 0.5).clamp(28.0, 38.0);
        let top_y = card.y + 30.0;

        enum QuickSlot<'a> {
            Shelf(usize, &'a ShelfItemPreview),
            Link(usize, &'a crate::core::config::LinkShortcutConfig),
        }
        let mut slots: Vec<QuickSlot> = Vec::with_capacity(4);
        for (i, s) in snapshot.shelf.items.iter().take(2).enumerate() {
            slots.push(QuickSlot::Shelf(i, s));
        }
        for (i, l) in snapshot.links.iter().enumerate() {
            if slots.len() >= 4 {
                break;
            }
            slots.push(QuickSlot::Link(i, l));
        }
        for (i, s) in snapshot.shelf.items.iter().skip(2).enumerate() {
            if slots.len() >= 4 {
                break;
            }
            slots.push(QuickSlot::Shelf(i + 2, s));
        }

        enum QuickGlyph<'a> {
            Bitmap(&'a ID2D1Bitmap1, f32, f32),
            Vector(VectorIcon, RgbaColor),
        }

        for (slot_idx, slot) in slots.into_iter().take(4).enumerate() {
            let col = slot_idx % 2;
            let row = slot_idx / 2;
            let tx = card.x + 12.0 + (col as f32) * (tile_w + gap);
            let ty = top_y + (row as f32) * (tile_h + gap);
            let rect = RectF::new(tx, ty, tile_w, tile_h);

            let (id, action, draggable, glyph, label, sub) = match slot {
                QuickSlot::Shelf(idx, item) => {
                    let flashed = snapshot.shelf.copied_flash_id == Some(item.id);
                    let badge_col = shelf_badge_color(item.kind_tag);
                    let glyph = if let Some((_, thumb)) =
                        self.shelf_thumbs.iter().find(|(sid, _)| *sid == item.id)
                    {
                        QuickGlyph::Bitmap(thumb, 24.0, 6.0)
                    } else if let Some(Some(bmp)) = item
                        .file_path
                        .as_ref()
                        .and_then(|p| self.icon_cache.get(&format!("file:{}", p.to_string_lossy())))
                    {
                        QuickGlyph::Bitmap(bmp, 20.0, 5.0)
                    } else if item.kind_tag == "LINK" {
                        QuickGlyph::Vector(VectorIcon::Globe, badge_col)
                    } else {
                        QuickGlyph::Vector(VectorIcon::Document, badge_col)
                    };
                    (
                        ControlId::QuickShelfTile(idx),
                        UiAction::ShelfRecallItem(idx),
                        item.is_file,
                        glyph,
                        if flashed {
                            "Copied!".to_string()
                        } else {
                            item.title.clone()
                        },
                        if item.subtitle.is_empty() {
                            item.kind_tag.to_string()
                        } else {
                            item.subtitle.clone()
                        },
                    )
                }
                QuickSlot::Link(idx, link) => {
                    let accent = browser_accent_color(&link.browser_name, &link.accent, theme.accent);
                    let glyph = if let Some(Some(bmp)) =
                        self.icon_cache.get(&format!("exe:{}", link.browser_exe))
                    {
                        QuickGlyph::Bitmap(bmp, 20.0, 5.0)
                    } else {
                        QuickGlyph::Vector(VectorIcon::Globe, accent)
                    };
                    (
                        ControlId::QuickLinkTile(idx),
                        UiAction::OpenLink(idx),
                        false,
                        glyph,
                        if link.label.is_empty() {
                            domain_subtitle(&link.url)
                        } else {
                            link.label.clone()
                        },
                        short_browser_tag(&link.browser_name).to_string(),
                    )
                }
            };

            let hovered = hits.hovered == Some(id);
            let pressed = hits.pressed == Some(id);
            let bg = if pressed {
                theme.accent
            } else if hovered {
                RgbaColor {
                    r: (theme.surface.r + 0.12).min(1.0),
                    g: (theme.surface.g + 0.12).min(1.0),
                    b: (theme.surface.b + 0.14).min(1.0),
                    a: theme.surface.a,
                }
            } else {
                theme.surface
            };
            let bg_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.x,
                    top: rect.y,
                    right: rect.x + rect.width,
                    bottom: rect.y + rect.height,
                },
                radiusX: 8.0,
                radiusY: 8.0,
            };
            let tc = if pressed {
                theme.background
            } else {
                theme.text
            };
            let lw: Vec<u16> = label.encode_utf16().collect();
            let sw: Vec<u16> = sub.encode_utf16().collect();
            let lr = D2D_RECT_F {
                left: rect.x + 36.0,
                top: rect.y + 2.0,
                right: rect.x + rect.width - 6.0,
                bottom: rect.y + 18.0,
            };
            let sr = D2D_RECT_F {
                left: rect.x + 36.0,
                top: rect.y + 16.0,
                right: rect.x + rect.width - 6.0,
                bottom: rect.y + rect.height - 2.0,
            };
            unsafe {
                self.dot_brush
                    .SetColor(&to_d2d_color(bg, snapshot.content_opacity * 0.95));
                self.d2d_context.FillRoundedRectangle(&bg_rr, &self.dot_brush);
                match glyph {
                    QuickGlyph::Bitmap(bmp, sz, rad) => {
                        let gx = rect.x + 6.0 + (24.0 - sz) * 0.5;
                        let gy = rect.y + (rect.height - sz) * 0.5;
                        self.draw_rounded_bitmap(
                            bmp,
                            RectF::new(gx, gy, sz, sz),
                            rad,
                            snapshot.content_opacity,
                        );
                    }
                    QuickGlyph::Vector(ico, col) => {
                        let icon_col = if pressed { theme.background } else { col };
                        self.text_brush
                            .SetColor(&to_d2d_color(icon_col, snapshot.content_opacity));
                        draw_vector_icon(
                            &self.d2d_context,
                            &self.text_brush,
                            ico,
                            rect.x + 18.0,
                            rect.y + rect.height * 0.5,
                            15.0,
                        );
                    }
                }
                self.d2d_context
                    .PushAxisAlignedClip(&bg_rr.rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                self.text_brush
                    .SetColor(&to_d2d_color(tc, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &lw,
                    &self.subtitle_format,
                    &lr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
                self.d2d_context.DrawText(
                    &sw,
                    &self.subtitle_format,
                    &sr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.d2d_context.PopAxisAlignedClip();
            }
            hits.push(HitRegion {
                id,
                rect,
                cursor: CursorKind::Pointer,
                action,
                draggable,
                slider: false,
            });
        }
    }

    unsafe fn draw_dashboard_calendar_card(
        &self,
        card: RectF,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let month_label = snapshot.calendar_view.month_label();
        let mw: Vec<u16> = month_label.encode_utf16().collect();
        let mr = D2D_RECT_F {
            left: card.x + 12.0,
            top: card.y + 7.0,
            right: card.x + card.width - 54.0,
            bottom: card.y + 24.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &mw,
                &self.title_format,
                &mr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.draw_button(
                ControlId::CalendarPrev,
                RectF::new(card.x + card.width - 50.0, card.y + 7.0, 18.0, 17.0),
                6.0,
                "<",
                false,
                snapshot.content_opacity,
                theme,
                UiAction::CalendarPrevMonth,
                false,
                hits,
            );
            self.draw_button(
                ControlId::CalendarNext,
                RectF::new(card.x + card.width - 28.0, card.y + 7.0, 18.0, 17.0),
                6.0,
                ">",
                false,
                snapshot.content_opacity,
                theme,
                UiAction::CalendarNextMonth,
                false,
                hits,
            );
        }

        let grid_x = card.x + 10.0;
        let col_w = (card.width - 20.0) / 7.0;
        let wk_y = card.y + 26.0;
        let weekdays = ["M", "T", "W", "T", "F", "S", "S"];
        for (i, w_lbl) in weekdays.iter().enumerate() {
            let ww: Vec<u16> = w_lbl.encode_utf16().collect();
            let wr = D2D_RECT_F {
                left: grid_x + (i as f32) * col_w,
                top: wk_y,
                right: grid_x + ((i + 1) as f32) * col_w,
                bottom: wk_y + 12.0,
            };
            unsafe {
                self.text_brush
                    .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity * 0.8));
                self.d2d_context.DrawText(
                    &ww,
                    &self.small_center_format,
                    &wr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        let cells = build_month_cells(snapshot.calendar_view, snapshot.calendar_today);
        let rows = (cells.len() / 7).max(5) as f32;
        let body_top = card.y + 39.0;
        let row_h = ((card.y + card.height - 6.0 - body_top) / rows).clamp(11.0, 16.0);
        for (idx, cell) in cells.iter().enumerate() {
            let col = (idx % 7) as f32;
            let row = (idx / 7) as f32;
            let cx = grid_x + col * col_w + col_w * 0.5;
            let cy = body_top + row * row_h + row_h * 0.5;

            if cell.is_today {
                let rad = (row_h * 0.46).min(7.5);
                let circ = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - rad,
                        top: cy - rad,
                        right: cx + rad,
                        bottom: cy + rad,
                    },
                    radiusX: rad,
                    radiusY: rad,
                };
                unsafe {
                    self.dot_brush
                        .SetColor(&to_d2d_color(theme.accent, snapshot.content_opacity));
                    self.d2d_context.FillRoundedRectangle(&circ, &self.dot_brush);
                }
            }

            let num = format!("{}", cell.day);
            let nw: Vec<u16> = num.encode_utf16().collect();
            let nr = D2D_RECT_F {
                left: grid_x + col * col_w,
                top: body_top + row * row_h,
                right: grid_x + (col + 1.0) * col_w,
                bottom: body_top + (row + 1.0) * row_h,
            };
            let tc = if cell.is_today {
                theme.background
            } else if cell.is_current_month {
                theme.text
            } else {
                theme.text_muted
            };
            let alpha = if cell.is_today {
                snapshot.content_opacity
            } else if cell.is_current_month {
                snapshot.content_opacity * 0.9
            } else {
                snapshot.content_opacity * 0.3
            };
            unsafe {
                self.text_brush.SetColor(&to_d2d_color(tc, alpha));
                self.d2d_context.DrawText(
                    &nw,
                    &self.small_center_format,
                    &nr,
                    &self.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }

    unsafe fn draw_dashboard_weather_card(
        &self,
        card: RectF,
        snapshot: &UiSnapshot,
        theme: &ThemeConfig,
        hits: &mut HitRegistry,
    ) {
        let cw: Vec<u16> = snapshot.weather.city.encode_utf16().collect();
        let cr = D2D_RECT_F {
            left: card.x + 12.0,
            top: card.y + 8.0,
            right: card.x + card.width - 38.0,
            bottom: card.y + 24.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &cw,
                &self.title_format,
                &cr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.draw_button(
                ControlId::WeatherRefresh,
                RectF::new(card.x + card.width - 30.0, card.y + 8.0, 20.0, 17.0),
                6.0,
                "↻",
                false,
                snapshot.content_opacity,
                theme,
                UiAction::WeatherRefresh,
                false,
                hits,
            );
        }

        unsafe {
            self.draw_weather_vector_icon(
                snapshot.weather.icon,
                card.x + 34.0,
                card.y + 52.0,
                snapshot.content_opacity,
                theme,
            );
        }
        let temp_w: Vec<u16> = snapshot.weather.temp_display.encode_utf16().collect();
        let cond_w: Vec<u16> = snapshot.weather.condition.encode_utf16().collect();
        let tr = D2D_RECT_F {
            left: card.x + 62.0,
            top: card.y + 30.0,
            right: card.x + card.width - 12.0,
            bottom: card.y + 60.0,
        };
        let cond_r = D2D_RECT_F {
            left: card.x + 62.0,
            top: card.y + 58.0,
            right: card.x + card.width - 12.0,
            bottom: card.y + 76.0,
        };
        unsafe {
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &temp_w,
                &self.large_format,
                &tr,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.text_brush
                .SetColor(&to_d2d_color(theme.text_muted, snapshot.content_opacity));
            self.d2d_context.DrawText(
                &cond_w,
                &self.subtitle_format,
                &cond_r,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        let status_label = match snapshot.dashboard_status_mode % 3 {
            1 => format!(
                "Timer · {}{}",
                snapshot.timer.formatted,
                if snapshot.timer.status == TimerStatus::Running {
                    " ●"
                } else {
                    ""
                }
            ),
            2 => {
                if snapshot.volume_muted {
                    "Audio · Muted".to_string()
                } else {
                    format!("Audio · {}%", (snapshot.volume_level * 100.0).round() as u32)
                }
            }
            _ => {
                if snapshot.battery.known {
                    format!(
                        "Battery · {}%{}",
                        snapshot.battery.percent,
                        if snapshot.battery.charging { " ⚡" } else { "" }
                    )
                } else {
                    format!("Timer · {}", snapshot.timer.formatted)
                }
            }
        };
        let status_icon = match snapshot.dashboard_status_mode % 3 {
            1 => VectorIcon::Timer,
            2 => VectorIcon::Speaker,
            _ => {
                if snapshot.battery.known {
                    VectorIcon::Battery
                } else {
                    VectorIcon::Timer
                }
            }
        };
        unsafe {
            self.draw_button_with_icon(
                ControlId::DashboardStatusCycle,
                RectF::new(
                    card.x + 12.0,
                    card.y + card.height - 28.0,
                    card.width - 24.0,
                    20.0,
                ),
                8.0,
                Some(status_icon),
                &status_label,
                false,
                snapshot.content_opacity,
                theme,
                UiAction::DashboardCycleStatus,
                false,
                hits,
            );
        }
    }

    unsafe fn draw_weather_vector_icon(
        &self,
        icon: WeatherIcon,
        cx: f32,
        cy: f32,
        opacity: f32,
        theme: &ThemeConfig,
    ) {
        let sun_col = RgbaColor::from_rgb_u8(0xFA, 0xCC, 0x15);
        let cloud_col = RgbaColor::from_rgb_u8(0xCB, 0xD5, 0xE1);
        let rain_col = RgbaColor::from_rgb_u8(0x38, 0xBD, 0xF8);
        let storm_col = RgbaColor::from_rgb_u8(0xF5, 0x9E, 0x0B);

        match icon {
            WeatherIcon::Sun => {
                let sun = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 10.0,
                        top: cy - 10.0,
                        right: cx + 10.0,
                        bottom: cy + 10.0,
                    },
                    radiusX: 10.0,
                    radiusY: 10.0,
                };
                unsafe {
                    self.dot_brush.SetColor(&to_d2d_color(sun_col, opacity));
                    self.d2d_context.FillRoundedRectangle(&sun, &self.dot_brush);
                }
            }
            WeatherIcon::PartlyCloudy => {
                let sun = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 12.0,
                        top: cy - 13.0,
                        right: cx + 2.0,
                        bottom: cy + 1.0,
                    },
                    radiusX: 7.0,
                    radiusY: 7.0,
                };
                let cloud = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 8.0,
                        top: cy - 4.0,
                        right: cx + 14.0,
                        bottom: cy + 10.0,
                    },
                    radiusX: 7.0,
                    radiusY: 7.0,
                };
                unsafe {
                    self.dot_brush.SetColor(&to_d2d_color(sun_col, opacity));
                    self.d2d_context.FillRoundedRectangle(&sun, &self.dot_brush);
                    self.dot_brush.SetColor(&to_d2d_color(cloud_col, opacity));
                    self.d2d_context.FillRoundedRectangle(&cloud, &self.dot_brush);
                }
            }
            WeatherIcon::Cloudy | WeatherIcon::Fog => {
                let c1 = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 12.0,
                        top: cy - 7.0,
                        right: cx + 12.0,
                        bottom: cy + 8.0,
                    },
                    radiusX: 7.5,
                    radiusY: 7.5,
                };
                unsafe {
                    self.dot_brush.SetColor(&to_d2d_color(cloud_col, opacity));
                    self.d2d_context.FillRoundedRectangle(&c1, &self.dot_brush);
                }
            }
            WeatherIcon::Rain | WeatherIcon::Snow | WeatherIcon::Storm => {
                let cloud = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 12.0,
                        top: cy - 11.0,
                        right: cx + 12.0,
                        bottom: cy + 3.0,
                    },
                    radiusX: 7.0,
                    radiusY: 7.0,
                };
                let drop_col = match icon {
                    WeatherIcon::Storm => storm_col,
                    WeatherIcon::Snow => theme.text,
                    _ => rain_col,
                };
                unsafe {
                    self.dot_brush.SetColor(&to_d2d_color(cloud_col, opacity));
                    self.d2d_context.FillRoundedRectangle(&cloud, &self.dot_brush);
                    self.dot_brush.SetColor(&to_d2d_color(drop_col, opacity));
                    for dx in [-6.0_f32, 0.0, 6.0] {
                        self.d2d_context.DrawLine(
                            D2D_POINT_2F {
                                x: cx + dx,
                                y: cy + 6.0,
                            },
                            D2D_POINT_2F {
                                x: cx + dx - 2.0,
                                y: cy + 12.0,
                            },
                            &self.dot_brush,
                            1.8,
                            None,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::extract_dominant_accent;

    #[test]
    fn dominant_accent_prefers_saturated_pixel_over_dark_background() {
        // 4 pixels in BGRA order: black, dark gray, vibrant cyan (#38BDF8), black
        let bgra = [
            0x05, 0x05, 0x05, 0xFF,
            0x18, 0x18, 0x18, 0xFF,
            0xF8, 0xBD, 0x38, 0xFF,
            0x08, 0x08, 0x08, 0xFF,
        ];
        let color = extract_dominant_accent(&bgra).expect("should extract cyan");
        assert!(color.b > color.r);
        assert!(color.b > 0.8);
    }
}
