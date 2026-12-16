use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1SolidColorBrush, D2D1_ROUNDED_RECT,
};

use crate::core::events::CardKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorIcon {
    Dashboard,
    Timer,
    Stats,
    Audio,
    Links,
    Shelf,
    Live,
    Cpu,
    Memory,
    Disk,
    Network,
    Battery,
    Headphones,
    HeadsetMic,
    Speaker,
    SpeakerMuted,
    Globe,
    Document,
    MusicNote,
    Bell,
}

impl From<CardKind> for VectorIcon {
    fn from(card: CardKind) -> Self {
        match card {
            CardKind::Dashboard => Self::Dashboard,
            CardKind::Timer => Self::Timer,
            CardKind::SysMon => Self::Stats,
            CardKind::Audio => Self::Audio,
            CardKind::Links => Self::Links,
            CardKind::Shelf => Self::Shelf,
            CardKind::Activity => Self::Live,
            CardKind::Media => Self::MusicNote,
        }
    }
}

/// Draw a lightweight monochrome Direct2D vector icon centered at `(cx, cy)` within
/// `size × size` logical DIPs using `brush`.
pub unsafe fn draw_vector_icon(
    ctx: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    icon: VectorIcon,
    cx: f32,
    cy: f32,
    size: f32,
) {
    let half = size * 0.5;
    let stroke = (size * 0.11).clamp(1.0, 1.5);
    unsafe {
        match icon {
            VectorIcon::Dashboard => {
                let s = (half - 1.2).max(2.0);
                for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let ox = dx * (s * 0.55);
                    let oy = dy * (s * 0.55);
                    let cell = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx + ox - s * 0.38,
                            top: cy + oy - s * 0.38,
                            right: cx + ox + s * 0.38,
                            bottom: cy + oy + s * 0.38,
                        },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    };
                    ctx.FillRoundedRectangle(&cell, brush);
                }
            }
            VectorIcon::Timer => {
                let r = half - 1.0;
                let ring = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - r,
                        top: cy - r + 0.5,
                        right: cx + r,
                        bottom: cy + r + 0.5,
                    },
                    radiusX: r,
                    radiusY: r,
                };
                ctx.DrawRoundedRectangle(&ring, brush, stroke, None);
                ctx.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy + 0.5 },
                    D2D_POINT_2F { x: cx, y: cy - r * 0.5 },
                    brush,
                    stroke,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy + 0.5 },
                    D2D_POINT_2F {
                        x: cx + r * 0.45,
                        y: cy + 0.5,
                    },
                    brush,
                    stroke,
                    None,
                );
            }
            VectorIcon::Stats => {
                let pts = [
                    (cx - half + 1.0, cy + 1.5),
                    (cx - half * 0.35, cy - half * 0.45),
                    (cx + half * 0.15, cy + half * 0.35),
                    (cx + half - 1.0, cy - half * 0.6),
                ];
                for pair in pts.windows(2) {
                    ctx.DrawLine(
                        D2D_POINT_2F {
                            x: pair[0].0,
                            y: pair[0].1,
                        },
                        D2D_POINT_2F {
                            x: pair[1].0,
                            y: pair[1].1,
                        },
                        brush,
                        stroke,
                        None,
                    );
                }
            }
            VectorIcon::Audio | VectorIcon::Speaker => {
                let box_r = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half + 1.0,
                        top: cy - half * 0.45,
                        right: cx - 0.5,
                        bottom: cy + half * 0.45,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                };
                ctx.FillRoundedRectangle(&box_r, brush);
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx + 1.5,
                        y: cy - half * 0.35,
                    },
                    D2D_POINT_2F {
                        x: cx + 1.5,
                        y: cy + half * 0.35,
                    },
                    brush,
                    stroke,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx + half - 1.0,
                        y: cy - half * 0.65,
                    },
                    D2D_POINT_2F {
                        x: cx + half - 1.0,
                        y: cy + half * 0.65,
                    },
                    brush,
                    stroke,
                    None,
                );
            }
            VectorIcon::Headphones => {
                let arch = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half + 1.5,
                        top: cy - half + 1.5,
                        right: cx + half - 1.5,
                        bottom: cy + half - 1.0,
                    },
                    radiusX: half - 1.5,
                    radiusY: half - 1.5,
                };
                ctx.DrawRoundedRectangle(&arch, brush, stroke, None);
                for side in [-1.0_f32, 1.0] {
                    let cup = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx + side * (half - 2.6) - 1.4,
                            top: cy - 1.0,
                            right: cx + side * (half - 2.6) + 1.4,
                            bottom: cy + half - 0.5,
                        },
                        radiusX: 1.2,
                        radiusY: 1.2,
                    };
                    ctx.FillRoundedRectangle(&cup, brush);
                }
            }
            VectorIcon::Links | VectorIcon::Globe => {
                let r = half - 1.0;
                let outer = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - r,
                        top: cy - r,
                        right: cx + r,
                        bottom: cy + r,
                    },
                    radiusX: r,
                    radiusY: r,
                };
                ctx.DrawRoundedRectangle(&outer, brush, stroke, None);
                ctx.DrawLine(
                    D2D_POINT_2F { x: cx - r, y: cy },
                    D2D_POINT_2F { x: cx + r, y: cy },
                    brush,
                    stroke * 0.85,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy - r },
                    D2D_POINT_2F { x: cx, y: cy + r },
                    brush,
                    stroke * 0.85,
                    None,
                );
            }
            VectorIcon::Shelf => {
                let tray = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half + 1.0,
                        top: cy - half * 0.55,
                        right: cx + half - 1.0,
                        bottom: cy + half * 0.7,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                ctx.DrawRoundedRectangle(&tray, brush, stroke, None);
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - half * 0.45,
                        y: cy - half * 0.85,
                    },
                    D2D_POINT_2F {
                        x: cx + half * 0.45,
                        y: cy - half * 0.85,
                    },
                    brush,
                    stroke,
                    None,
                );
            }
            VectorIcon::Live => {
                let dot = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 3.0,
                        top: cy - 3.0,
                        right: cx + 3.0,
                        bottom: cy + 3.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                ctx.FillRoundedRectangle(&dot, brush);
            }
            VectorIcon::Cpu => {
                let body = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half + 2.0,
                        top: cy - half + 2.0,
                        right: cx + half - 2.0,
                        bottom: cy + half - 2.0,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                ctx.DrawRoundedRectangle(&body, brush, stroke, None);
                let core = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 1.8,
                        top: cy - 1.8,
                        right: cx + 1.8,
                        bottom: cy + 1.8,
                    },
                    radiusX: 0.8,
                    radiusY: 0.8,
                };
                ctx.FillRoundedRectangle(&core, brush);
            }
            VectorIcon::Memory => {
                for (i, h_ratio) in [0.55_f32, 0.9, 0.7].iter().enumerate() {
                    let bx = cx - half + 1.6 + (i as f32) * (size * 0.28);
                    let bh = (size - 3.0) * h_ratio;
                    let stick = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: bx,
                            top: cy + (half - 1.5) - bh,
                            right: bx + 2.0,
                            bottom: cy + (half - 1.5),
                        },
                        radiusX: 0.8,
                        radiusY: 0.8,
                    };
                    ctx.FillRoundedRectangle(&stick, brush);
                }
            }
            VectorIcon::Disk => {
                let drive = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half + 1.0,
                        top: cy - half * 0.55,
                        right: cx + half - 1.0,
                        bottom: cy + half * 0.55,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                };
                ctx.DrawRoundedRectangle(&drive, brush, stroke, None);
                let led = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx + half - 4.2,
                        top: cy - 1.0,
                        right: cx + half - 2.2,
                        bottom: cy + 1.0,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                };
                ctx.FillRoundedRectangle(&led, brush);
            }
            VectorIcon::Network => {
                // Up & down dual transfer arrows
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - 2.2,
                        y: cy + half * 0.65,
                    },
                    D2D_POINT_2F {
                        x: cx - 2.2,
                        y: cy - half * 0.65,
                    },
                    brush,
                    stroke,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx + 2.2,
                        y: cy - half * 0.65,
                    },
                    D2D_POINT_2F {
                        x: cx + 2.2,
                        y: cy + half * 0.65,
                    },
                    brush,
                    stroke,
                    None,
                );
            }
            VectorIcon::Battery => {
                let body = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half + 1.0,
                        top: cy - half * 0.52,
                        right: cx + half - 2.5,
                        bottom: cy + half * 0.52,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                ctx.DrawRoundedRectangle(&body, brush, stroke, None);
                let tip = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx + half - 2.2,
                        top: cy - 1.5,
                        right: cx + half - 0.8,
                        bottom: cy + 1.5,
                    },
                    radiusX: 0.6,
                    radiusY: 0.6,
                };
                ctx.FillRoundedRectangle(&tip, brush);
            }
            VectorIcon::Document => {
                let page = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half * 0.72,
                        top: cy - half + 1.0,
                        right: cx + half * 0.72,
                        bottom: cy + half - 1.0,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                ctx.DrawRoundedRectangle(&page, brush, stroke, None);
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - half * 0.38,
                        y: cy - 1.0,
                    },
                    D2D_POINT_2F {
                        x: cx + half * 0.38,
                        y: cy - 1.0,
                    },
                    brush,
                    stroke * 0.85,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - half * 0.38,
                        y: cy + 2.0,
                    },
                    D2D_POINT_2F {
                        x: cx + half * 0.38,
                        y: cy + 2.0,
                    },
                    brush,
                    stroke * 0.85,
                    None,
                );
            }
            VectorIcon::MusicNote => {
                let head_l = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half * 0.65,
                        top: cy + half * 0.15,
                        right: cx - half * 0.15,
                        bottom: cy + half * 0.65,
                    },
                    radiusX: half * 0.25,
                    radiusY: half * 0.25,
                };
                let head_r = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx + half * 0.15,
                        top: cy,
                        right: cx + half * 0.65,
                        bottom: cy + half * 0.5,
                    },
                    radiusX: half * 0.25,
                    radiusY: half * 0.25,
                };
                ctx.FillRoundedRectangle(&head_l, brush);
                ctx.FillRoundedRectangle(&head_r, brush);
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - half * 0.2,
                        y: cy + half * 0.35,
                    },
                    D2D_POINT_2F {
                        x: cx - half * 0.2,
                        y: cy - half * 0.55,
                    },
                    brush,
                    stroke,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx + half * 0.6,
                        y: cy + half * 0.22,
                    },
                    D2D_POINT_2F {
                        x: cx + half * 0.6,
                        y: cy - half * 0.72,
                    },
                    brush,
                    stroke,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - half * 0.2,
                        y: cy - half * 0.55,
                    },
                    D2D_POINT_2F {
                        x: cx + half * 0.6,
                        y: cy - half * 0.72,
                    },
                    brush,
                    stroke * 1.35,
                    None,
                );
            }
            VectorIcon::HeadsetMic => {
                let arc_r = (half - 1.5).max(3.0);
                let top_band = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - arc_r,
                        top: cy - arc_r,
                        right: cx + arc_r,
                        bottom: cy + arc_r * 0.45,
                    },
                    radiusX: arc_r * 0.7,
                    radiusY: arc_r * 0.7,
                };
                ctx.DrawRoundedRectangle(&top_band, brush, stroke, None);
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx + arc_r * 0.8,
                        y: cy + arc_r * 0.35,
                    },
                    D2D_POINT_2F {
                        x: cx + 1.0,
                        y: cy + arc_r * 0.85,
                    },
                    brush,
                    stroke,
                    None,
                );
            }
            VectorIcon::SpeakerMuted => {
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - half + 1.5,
                        y: cy - half + 1.5,
                    },
                    D2D_POINT_2F {
                        x: cx + half - 1.5,
                        y: cy + half - 1.5,
                    },
                    brush,
                    stroke,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - half + 1.5,
                        y: cy + half - 1.5,
                    },
                    D2D_POINT_2F {
                        x: cx + half - 1.5,
                        y: cy - half + 1.5,
                    },
                    brush,
                    stroke,
                    None,
                );
            }
            VectorIcon::Bell => {
                let dome = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - half * 0.62,
                        top: cy - half * 0.78,
                        right: cx + half * 0.62,
                        bottom: cy + half * 0.48,
                    },
                    radiusX: half * 0.55,
                    radiusY: half * 0.55,
                };
                ctx.DrawRoundedRectangle(&dome, brush, stroke, None);
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - half * 0.82,
                        y: cy + half * 0.52,
                    },
                    D2D_POINT_2F {
                        x: cx + half * 0.82,
                        y: cy + half * 0.52,
                    },
                    brush,
                    stroke,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx - 1.5,
                        y: cy + half * 0.82,
                    },
                    D2D_POINT_2F {
                        x: cx + 1.5,
                        y: cy + half * 0.82,
                    },
                    brush,
                    stroke * 1.2,
                    None,
                );
            }
        }
    }
}
