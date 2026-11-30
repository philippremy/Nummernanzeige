//! The main window: the current number on the left, the history on the right.

use std::{collections::VecDeque, time::Duration};

use gpui::{
    Animation, AnimationExt, Context, Div, Entity, FontWeight, Hsla, Pixels, Render, Task, Window,
    div, prelude::*, px, rgb,
};
use palette::IntoColor;

use crate::settings::{AppSettings, HistoryColorMethod, NumberType};

/// The renderable struct
pub(crate) struct StatusDisplay {
    /// Shared with the settings window
    settings: Entity<AppSettings>,
    /// The most recent numbers, newest first, at most `history_length`
    history: VecDeque<NumberType>,
    /// The current number, if any
    current_number: Option<NumberType>,
    /// The current animation index for the current number
    current_number_anim_id: (&'static str, usize),
    /// Moves the current number to the history after the set time; replaced
    /// (and so cancelled) by every new number
    demotion_timer: Option<Task<()>>,
}

impl StatusDisplay {
    pub(crate) fn new(settings: Entity<AppSettings>, cx: &mut Context<Self>) -> Self {
        // Redraw whenever a setting changes.
        cx.observe(&settings, |this, settings, cx| {
            let length = settings.read(cx).history_length;
            this.history.truncate(length);
            cx.notify();
        })
        .detach();
        Self {
            settings,
            history: VecDeque::new(),
            current_number: None,
            current_number_anim_id: ("current_number_anim", 0usize),
            demotion_timer: None,
        }
    }

    /// Shows `number` as the current number. The previous one moves to the
    /// history.
    pub(crate) fn show_number(&mut self, number: NumberType, cx: &mut Context<Self>) {
        self.demote_current_to_history(cx);
        self.current_number = Some(number);
        self.current_number_anim_id.1 += 1;

        let settings = self.settings.read(cx);
        self.demotion_timer = settings.demotion_timer_enabled.then(|| {
            let delay = Duration::from_millis(settings.demotion_timer_duration);
            let shown = self.current_number_anim_id.1;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |this, cx| {
                    // Only if no newer number arrived in the meantime.
                    if this.current_number_anim_id.1 == shown {
                        this.demote_current_to_history(cx);
                        cx.notify();
                    }
                });
            })
        });
        cx.notify();
    }

    /// Moves the current number - if any - to the front of the history,
    /// dropping the oldest entry beyond `history_length`.
    fn demote_current_to_history(&mut self, cx: &mut Context<Self>) {
        if let Some(current_number) = self.current_number.take() {
            self.history.push_front(current_number);
            self.history
                .truncate(self.settings.read(cx).history_length);
        }
    }

    /// Performs adaptive pixel scaling.
    /// Given a base pixel size, it calculates the current width ratio of the
    /// window and scales down the pixels accordingly, if the window has a
    /// smaller width than what the display allows for.
    fn adaptive_font_size(window: &mut Window, cx: &mut Context<Self>, base_pixels: Pixels) -> Pixels {
        let Some(display) = window.display(cx).or_else(|| cx.primary_display()) else {
            return base_pixels;
        };
        let max_width = display.bounds().size.width;
        let current_width = window.bounds().size.width;
        base_pixels * (current_width / max_width)
    }

    /// Fades the history entry at `index` according to the coloring method:
    ///
    /// - None: The color is unified for all entries.
    /// - Hsla: The lightness moves towards the middle with every entry.
    /// - Opacity: The whole entry becomes more transparent with every entry.
    fn perform_history_coloring(
        index: usize,
        length: usize,
        method: HistoryColorMethod,
        color: u32,
        element: Div,
    ) -> Div {
        let step = (index as f32 / length.max(1) as f32) / 2.0;
        match method {
            HistoryColorMethod::None => element.text_color(rgb(color)),
            HistoryColorMethod::Hsla => {
                let mut hsla: Hsla = rgb(color).into_color();
                hsla.lightness = if hsla.lightness >= 0.5 {
                    (hsla.lightness - step).clamp(0.0, 1.0)
                } else {
                    (hsla.lightness + step).clamp(0.0, 1.0)
                };
                element.text_color(hsla)
            }
            HistoryColorMethod::Opacity => element
                .text_color(rgb(color))
                .opacity((1.0 - step).clamp(0.0, 1.0)),
        }
    }
}

/// The text scale of the appear animation at `progress` (0 to 1 over the
/// whole animation): grows from 0 to the peak, holds, then settles to 1.
/// Growing decelerates into the peak; settling eases in and out.
fn appear_scale(settings: &AppSettings, progress: f32) -> f32 {
    let total = settings.appear_total_duration() as f32;
    if !settings.appear_animation_enabled || total <= 0.0 {
        return 1.0;
    }
    let peak = settings.appear_peak_scale;
    let elapsed = progress.clamp(0.0, 1.0) * total;
    let grow_end = settings.appear_grow_duration as f32;
    let settle_start = grow_end + settings.appear_hold_duration as f32;

    if elapsed < grow_end {
        let t = elapsed / grow_end;
        peak * (1.0 - (1.0 - t).powi(3))
    } else if elapsed < settle_start {
        peak
    } else if settings.appear_settle_duration == 0 {
        1.0
    } else {
        let t = ((elapsed - settle_start) / settings.appear_settle_duration as f32).min(1.0);
        let ease_in_out = t * t * (3.0 - 2.0 * t);
        peak + (1.0 - peak) * ease_in_out
    }
}

impl StatusDisplay {
    /// The split view: the current number on the left, the history on the
    /// right. `scale` shrinks everything for the miniature in the settings
    /// window (1.0 in the display window itself); `number_size` is the size
    /// of the current number, `height` the height of the window.
    pub(crate) fn content(
        &self,
        settings: &AppSettings,
        scale: f32,
        number_size: Pixels,
        height: Pixels,
    ) -> Div {
        let scaled = |pixels: f32| px(pixels * scale);
        let settings = settings.clone();
        let padding = scaled(32.0);
        let label_size = scaled(settings.label_size as f32);
        // Set explicitly, so the space the heading takes is known.
        let label_line_height = label_size * 1.25;
        let history_gap = scaled(settings.history_entry_gap as f32);

        // The heading and the history below it are centred together; the
        // entries shrink once they would no longer fit below the heading.
        let count = self.history.len();
        let available = height - padding * 2.0 - label_line_height - padding;
        let fitting = (available - history_gap * count.saturating_sub(1) as f32) / count.max(1) as f32;
        let entry_height = (scaled(settings.history_max_size as f32) - history_gap)
            .min(fitting)
            .max(px(1.0));
        let font = settings.font.clone();
        // Without animation, the animation runs for an instant at full size.
        let animation_length = if settings.appear_animation_enabled {
            settings.appear_total_duration().max(1)
        } else {
            1
        };
        let animation_settings = settings.clone();

        div()
            .w_full()
            .h_full()
            .pt(scaled(32.0))
            .pb(scaled(32.0))
            .bg(rgb(settings.window_bg_color))
            .flex()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .h_full()
                    .flex_1()
                    .gap(scaled(32.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .items_end()
                            .text_color(rgb(settings.label_color))
                            .font_weight(FontWeight::LIGHT)
                            .text_size(label_size)
                            .line_height(label_line_height)
                            .child("Now starting:"),
                    )
                    // Without a number there is no row at all, so the heading
                    // sits exactly in the middle.
                    .when_some(self.current_number, |column, number| {
                        column.child(
                            div()
                                .w_full()
                                .text_color(rgb(settings.number_color))
                                .font_family(font.clone())
                                .font_weight(FontWeight::BLACK)
                                .flex()
                                .justify_center()
                                .items_center()
                                .child(number.to_string())
                                // Each new number gets a new animation id, so
                                // its animation plays once.
                                .with_animation(
                                    self.current_number_anim_id,
                                    Animation::new(Duration::from_millis(animation_length)),
                                    move |this, progress: f32| {
                                        let scale = appear_scale(&animation_settings, progress);
                                        // The row grows and shrinks with the
                                        // number, so the heading glides up as
                                        // the number appears and is never
                                        // overlapped by it.
                                        this.h(number_size * scale).text_size(number_size * scale)
                                    },
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .h_full()
                    .w(px((2.0 * scale).max(1.0)))
                    .bg(rgb(settings.divider_color))
                    .block(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(padding)
                    .h_full()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .text_color(rgb(settings.label_color))
                            .font_weight(FontWeight::LIGHT)
                            .text_size(label_size)
                            .line_height(label_line_height)
                            .child("Recently played:"),
                    )
                    .when(count > 0, |column| {
                        column.child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(history_gap)
                                .font_weight(FontWeight::BOLD)
                                .font_family(font)
                                .children(self.history.iter().enumerate().map(
                                    |(index, history_entry)| {
                                        Self::perform_history_coloring(
                                            index,
                                            settings.history_length,
                                            settings.history_color_mode,
                                            settings.number_color,
                                            div()
                                                .h(entry_height)
                                                .line_height(entry_height)
                                                .text_size(entry_height * 0.75)
                                                .child(history_entry.to_string()),
                                        )
                                    },
                                )),
                        )
                    }),
            )
    }
}

impl Render for StatusDisplay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings.read(cx).clone();
        let number_size =
            Self::adaptive_font_size(window, cx, px(settings.current_number_size as f32));
        self.content(&settings, 1.0, number_size, window.viewport_size().height)
    }
}
