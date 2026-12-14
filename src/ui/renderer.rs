use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT, ID2D1Bitmap1, ID2D1Device,
    ID2D1DeviceContext, ID2D1Factory1, ID2D1Image, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, IDXGISwapChain2, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::core::{Interface, Result};

use crate::core::state::{RgbaColor, ThemeConfig, UiSnapshot, CANVAS_MAX_WIDTH, TOP_PADDING};
use crate::ui::geometry::pill_rect_from_snapshot;

pub struct Renderer {
    _d3d_device: ID3D11Device,
    _d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    d2d_context: ID2D1DeviceContext,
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

        Ok(Self {
            _d3d_device: d3d_device,
            _d2d_factory: d2d_factory,
            _d2d_device: d2d_device,
            d2d_context,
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
            width_px,
            height_px,
            dpi,
        })
    }

    pub fn frame_waitable(&self) -> HANDLE {
        self.frame_waitable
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
                .SetColor(&to_d2d_color(theme.accent, snapshot.content_opacity));
            self.text_brush
                .SetColor(&to_d2d_color(theme.text, snapshot.content_opacity));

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

            if snapshot.content_opacity > 0.01 {
                let bar_w = (pill.width - 40.0).max(0.0);
                let bar_h = 6.0;
                let bar_x = pill.x + 20.0;
                let bar_y = pill.y + pill.height - 18.0;
                let accent_bar = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bar_x,
                        top: bar_y,
                        right: bar_x + bar_w * 0.45,
                        bottom: bar_y + bar_h,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                self.d2d_context
                    .FillRoundedRectangle(&accent_bar, &self.accent_brush);

                let dot_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill.x + 20.0,
                        top: pill.y + 18.0,
                        right: pill.x + 28.0,
                        bottom: pill.y + 26.0,
                    },
                    radiusX: 4.0,
                    radiusY: 4.0,
                };
                self.d2d_context
                    .FillRoundedRectangle(&dot_rect, &self.text_brush);
            }

            self.d2d_context.EndDraw(None, None)?;
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;
            self.dcomp_device.Commit()?;
        }

        Ok(())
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
