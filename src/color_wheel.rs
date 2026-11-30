//! A color picker: a hue/saturation wheel plus a brightness slider.
//!
//! The wheel is a picture rendered once (hue around the circle, saturation
//! from the centre outwards, at full brightness). Lower brightness is shown by
//! laying black of matching opacity over it, which is exactly how HSV's
//! "value" darkens a color, so the picture never has to be rendered again.

use std::{cell::OnceCell, f32::consts::TAU, rc::Rc, sync::Arc};

use gpui::{
    App, Bounds, Corners, CursorStyle, DispatchPhase, ElementId, Entity, Hitbox, HitboxBehavior,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    RenderImage, Window, canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px,
    rgb, rgba, size,
};

/// Diameter of the wheel, in pixels.
const WHEEL_SIZE: f32 = 176.0;
/// Height of the brightness slider, in pixels.
const SLIDER_HEIGHT: f32 = 16.0;
/// The wheel picture has this many image pixels per screen pixel, so it
/// stays sharp on high-resolution displays.
const IMAGE_SCALE: u32 = 2;
/// Diameter of the round handles.
const HANDLE_SIZE: f32 = 14.0;

/// A color as hue, saturation and value (brightness), each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsv {
    h: f32,
    s: f32,
    v: f32,
}

impl Hsv {
    fn from_rgb(color: u32) -> Self {
        let [r, g, b] = [16, 8, 0].map(|shift| ((color >> shift) & 0xff) as f32 / 255.0);
        let max = r.max(g).max(b);
        let delta = max - r.min(g).min(b);
        let h = if delta == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / delta).rem_euclid(6.0) / 6.0
        } else if max == g {
            ((b - r) / delta + 2.0) / 6.0
        } else {
            ((r - g) / delta + 4.0) / 6.0
        };
        let s = if max == 0.0 { 0.0 } else { delta / max };
        Self { h, s, v: max }
    }

    fn to_rgb(self) -> u32 {
        let h = self.h.rem_euclid(1.0) * 6.0;
        let c = self.v * self.s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = self.v - c;
        let channel = |value: f32| (((value + m) * 255.0).round().clamp(0.0, 255.0)) as u32;
        (channel(r) << 16) | (channel(g) << 8) | channel(b)
    }
}

/// Reads a hex color code: six digits (`e2e8f0`) or the short form of three
/// (`fff`), with or without a leading `#`, in any case.
pub(crate) fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        6 => u32::from_str_radix(digits, 16).ok(),
        3 => {
            let short = u32::from_str_radix(digits, 16).ok()?;
            Some(
                [8, 4, 0]
                    .into_iter()
                    .fold(0, |color, shift| (color << 8) | (((short >> shift) & 0xf) * 0x11)),
            )
        }
        _ => None,
    }
}

/// `color` as `#RRGGBB`.
pub(crate) fn format_hex(color: u32) -> String {
    format!("#{color:06X}")
}

/// Which part of the picker the mouse is dragging.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Wheel,
    Slider,
}

/// Remembers hue and saturation across renders: a grey or black color alone
/// would lose them, and the handles would jump.
struct PickerState {
    hsv: Hsv,
    /// The color `hsv` corresponds to. If the setting changes elsewhere, the
    /// picker takes the new color over.
    color: u32,
    dragging: Option<Part>,
}

type OnChange = Rc<dyn Fn(u32, &mut Window, &mut App)>;

/// A color picker for `color` (0xRRGGBB). `on_change` receives every new
/// color while the user clicks or drags.
pub(crate) fn color_picker(
    id: impl Into<ElementId>,
    color: u32,
    on_change: impl Fn(u32, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let state = window.use_keyed_state(id, cx, |_, _| PickerState {
        hsv: Hsv::from_rgb(color),
        color,
        dragging: None,
    });
    if state.read(cx).color != color {
        state.update(cx, |state, _| {
            state.hsv = Hsv::from_rgb(color);
            state.color = color;
        });
    }
    let on_change: OnChange = Rc::new(on_change);

    div()
        .flex()
        .flex_col()
        .gap_3()
        .w(px(WHEEL_SIZE))
        .child(wheel(state.clone(), on_change.clone()).size(px(WHEEL_SIZE)))
        .child(
            slider(state, on_change)
                .w(px(WHEEL_SIZE))
                .h(px(SLIDER_HEIGHT)),
        )
}

/// Sets the picker to `hsv` and reports the resulting color.
fn pick(state: &Entity<PickerState>, hsv: Hsv, on_change: &OnChange, window: &mut Window, cx: &mut App) {
    let color = hsv.to_rgb();
    state.update(cx, |state, cx| {
        state.hsv = hsv;
        state.color = color;
        cx.notify();
    });
    on_change(color, window, cx);
}

/// Registers the mouse handling shared by wheel and slider: pressing on the
/// part starts a drag, moving continues it, releasing ends it. `at` turns a
/// mouse position into the new color.
fn handle_mouse(
    part: Part,
    hitbox: &Hitbox,
    state: &Entity<PickerState>,
    on_change: &OnChange,
    at: impl Fn(Point<Pixels>, Hsv) -> Hsv + Clone + 'static,
    window: &mut Window,
) {
    window.set_cursor_style(CursorStyle::Crosshair, hitbox);

    let (hitbox, down_state, down_change, down_at) =
        (hitbox.clone(), state.clone(), on_change.clone(), at.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Left
            && hitbox.is_hovered(window)
        {
            down_state.update(cx, |state, _| state.dragging = Some(part));
            let hsv = down_at(event.position, down_state.read(cx).hsv);
            pick(&down_state, hsv, &down_change, window, cx);
            cx.stop_propagation();
        }
    });

    let (move_state, move_change) = (state.clone(), on_change.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || move_state.read(cx).dragging != Some(part) {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            move_state.update(cx, |state, _| state.dragging = None);
            return;
        }
        let hsv = at(event.position, move_state.read(cx).hsv);
        pick(&move_state, hsv, &move_change, window, cx);
    });

    let up_state = state.clone();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && up_state.read(cx).dragging == Some(part) {
            up_state.update(cx, |state, _| state.dragging = None);
        }
    });
}

/// A round handle centred on `center`, filled with `color`.
fn handle(center: Point<Pixels>, color: u32) -> PaintQuad {
    let radius = px(HANDLE_SIZE / 2.0);
    PaintQuad::new(Bounds::new(
        point(center.x - radius, center.y - radius),
        size(radius * 2.0, radius * 2.0),
    ))
    .corner_radii(radius)
    .background(rgb(color))
    .border_widths(px(2.0))
    .border_color(rgb(0xffffff))
}

fn wheel(state: Entity<PickerState>, on_change: OnChange) -> gpui::Canvas<Hitbox> {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let radius = bounds.size.width / 2.0;
            let center = bounds.center();
            let _ = window.paint_image(
                bounds,
                bounds,
                Corners::all(radius),
                0.0,
                wheel_image(),
                0,
                false,
            );

            let hsv = state.read(cx).hsv;
            let darkness = ((1.0 - hsv.v) * 255.0).round() as u32;
            if darkness > 0 {
                window.paint_quad(
                    PaintQuad::new(bounds)
                        .corner_radii(radius)
                        .background(rgba(darkness)),
                );
            }
            let angle = hsv.h * TAU;
            let distance = radius * hsv.s;
            window.paint_quad(handle(
                point(
                    center.x + distance * angle.cos(),
                    center.y - distance * angle.sin(),
                ),
                hsv.to_rgb(),
            ));

            let wheel_radius = f32::from(radius);
            handle_mouse(
                Part::Wheel,
                &hitbox,
                &state,
                &on_change,
                move |position, hsv| {
                    let dx = f32::from(position.x - center.x) / wheel_radius;
                    let dy = f32::from(position.y - center.y) / wheel_radius;
                    Hsv {
                        h: (-dy).atan2(dx).rem_euclid(TAU) / TAU,
                        s: dx.hypot(dy).min(1.0),
                        v: hsv.v,
                    }
                },
                window,
            );
        },
    )
}

fn slider(state: Entity<PickerState>, on_change: OnChange) -> gpui::Canvas<Hitbox> {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let hsv = state.read(cx).hsv;
            let full = Hsv { v: 1.0, ..hsv }.to_rgb();
            let radius = bounds.size.height / 2.0;
            window.paint_quad(
                PaintQuad::new(bounds)
                    .corner_radii(radius)
                    .background(linear_gradient(
                        90.0,
                        linear_color_stop(rgb(0x000000), 0.0),
                        linear_color_stop(rgb(full), 1.0),
                    ))
                    .border_widths(px(1.0))
                    .border_color(rgba(0xffffff33)),
            );
            // The handle travels between the rounded ends.
            let travel = bounds.size.width - radius * 2.0;
            window.paint_quad(handle(
                point(bounds.left() + radius + travel * hsv.v, bounds.center().y),
                hsv.to_rgb(),
            ));

            let (left, travel) = (bounds.left() + radius, f32::from(travel));
            handle_mouse(
                Part::Slider,
                &hitbox,
                &state,
                &on_change,
                move |position, hsv| Hsv {
                    v: (f32::from(position.x - left) / travel).clamp(0.0, 1.0),
                    ..hsv
                },
                window,
            );
        },
    )
}

thread_local! {
    static WHEEL_IMAGE: OnceCell<Arc<RenderImage>> = const { OnceCell::new() };
}

/// The hue/saturation wheel at full brightness, rendered on first use.
fn wheel_image() -> Arc<RenderImage> {
    WHEEL_IMAGE.with(|cell| {
        cell.get_or_init(|| {
            let side = WHEEL_SIZE as u32 * IMAGE_SCALE;
            let radius = side as f32 / 2.0;
            let mut pixels = Vec::with_capacity((side * side * 4) as usize);
            for y in 0..side {
                for x in 0..side {
                    let dx = x as f32 + 0.5 - radius;
                    let dy = y as f32 + 0.5 - radius;
                    let distance = dx.hypot(dy);
                    // Soft edge, one image pixel wide.
                    let coverage = (radius - distance + 0.5).clamp(0.0, 1.0);
                    let color = Hsv {
                        h: (-dy).atan2(dx).rem_euclid(TAU) / TAU,
                        s: (distance / radius).min(1.0),
                        v: 1.0,
                    }
                    .to_rgb();
                    // GPUI images are BGRA.
                    pixels.extend_from_slice(&[
                        color as u8,
                        (color >> 8) as u8,
                        (color >> 16) as u8,
                        (coverage * 255.0).round() as u8,
                    ]);
                }
            }
            let buffer = image::RgbaImage::from_raw(side, side, pixels)
                .expect("buffer has side * side pixels");
            Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
        })
        .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips() {
        for color in [0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0x171717, 0xe2e8f0, 0x74ade8] {
            assert_eq!(Hsv::from_rgb(color).to_rgb(), color, "{color:06x}");
        }
        let red = Hsv::from_rgb(0xff0000);
        assert_eq!(parse_hex("#E2E8F0"), Some(0xe2e8f0));
        assert_eq!(parse_hex(" e2e8f0 "), Some(0xe2e8f0));
        assert_eq!(parse_hex("#f80"), Some(0xff8800));
        assert_eq!(parse_hex("+12345"), None);
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("ggg"), None);
        assert_eq!(format_hex(0x0a0b0c), "#0A0B0C");
        assert_eq!((red.h, red.s, red.v), (0.0, 1.0, 1.0));
    }
}
