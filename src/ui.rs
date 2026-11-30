//! The building blocks of the settings window, styled after Zed's settings
//! page (One Dark colors): sections of rows, each with a title and a short
//! explanation on the left and its control on the right.

use gpui::{
    Anchor, AnyElement, App, ClickEvent, Div, ElementId, Entity, Focusable as _, Hsla, IntoElement,
    MouseDownEvent, Pixels, SharedString, Stateful, Window, anchored, deferred, div, prelude::*,
    px, rgb, rgba,
};
use palette::IntoColor as _;
use gpui_ce_elements::{
    editable_text::{EditableTextElement, EditableTextState, text_input},
    switch::{BaseSwitch, BaseSwitchThumb},
};

/// The colors of the settings window.
pub(crate) mod theme {
    /// Window background
    pub(crate) const BACKGROUND: u32 = 0x282c33;
    /// Cards holding the rows
    pub(crate) const SURFACE: u32 = 0x2f343e;
    /// Text fields and inactive buttons
    pub(crate) const INPUT: u32 = 0x22262d;
    pub(crate) const BORDER: u32 = 0x464b57;
    pub(crate) const BORDER_SUBTLE: u32 = 0x363c46;
    pub(crate) const TEXT: u32 = 0xdce0e5;
    pub(crate) const TEXT_MUTED: u32 = 0xa9afbc;
    pub(crate) const PLACEHOLDER: u32 = 0x878a98;
    pub(crate) const ACCENT: u32 = 0x74ade8;
    pub(crate) const ACCENT_TEXT: u32 = 0x1b1f26;
    pub(crate) const ERROR: u32 = 0xd07277;
    pub(crate) const SUCCESS: u32 = 0xa1c181;
}

/// Opacity of rows whose setting currently has no effect.
const DISABLED_OPACITY: f32 = 0.45;

fn hsla(color: u32) -> Hsla {
    rgb(color).into_color()
}

/// A titled group of setting rows.
pub(crate) fn section(title: &'static str, rows: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .px_1()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(theme::TEXT))
                .child(title),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .rounded_lg()
                .border_1()
                .border_color(rgb(theme::BORDER_SUBTLE))
                .bg(rgb(theme::SURFACE))
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .when(index > 0, |this| {
                            this.border_t_1().border_color(rgb(theme::BORDER_SUBTLE))
                        })
                        .child(row)
                })),
        )
}

/// One setting: title and explanation on the left, its control on the
/// right, with `reset` (see [`reset_button`]) in front of it when the
/// setting differs from its default. A disabled row is dimmed; its control
/// should be disabled as well.
pub(crate) fn setting_row(
    title: &'static str,
    description: impl Into<SharedString>,
    enabled: bool,
    reset: Option<AnyElement>,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_6()
        .px_4()
        .py_3()
        .when(!enabled, |this| this.opacity(DISABLED_OPACITY))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().text_color(rgb(theme::TEXT)).child(title))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::TEXT_MUTED))
                        .child(description.into()),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .children(reset)
                .child(control),
        )
}

/// A small button that sets a setting back to its default.
pub(crate) fn reset_button(
    id: impl Into<ElementId>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .text_xs()
        .text_color(rgb(theme::TEXT_MUTED))
        .cursor_pointer()
        .hover_style(|style| style.bg(rgb(theme::BORDER_SUBTLE)).text_color(rgb(theme::TEXT)))
        .on_click(on_click)
        .child("Standard")
        .into_any_element()
}

/// A small explanation or error below a control.
pub(crate) fn hint(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_xs().text_color(rgb(color)).child(text.into())
}

/// An on/off switch.
pub(crate) fn switch(
    id: impl Into<ElementId>,
    checked: bool,
    enabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> BaseSwitch {
    BaseSwitch::new(id)
        .checked(checked)
        .disabled(!enabled)
        .on_change(on_change)
        .flex()
        .flex_none()
        .items_center()
        .w(px(36.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .focus_style(|style| style.border_color(rgb(theme::ACCENT)))
        .with_state(|base, checked, disabled| {
            base.bg(rgb(if checked { theme::ACCENT } else { theme::INPUT }))
                .when(checked, |base| base.justify_end())
                .when(!disabled, |base| base.cursor_pointer())
                .child(
                    BaseSwitchThumb::new("thumb")
                        .size(px(14.))
                        .flex_none()
                        .rounded_full()
                        .bg(rgb(if checked { theme::ACCENT_TEXT } else { theme::TEXT_MUTED })),
                )
        })
}

/// A row of buttons of which exactly one is selected.
pub(crate) fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: impl IntoIterator<Item = (T, &'static str)>,
    selected: T,
    enabled: bool,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    div()
        .flex()
        .p(px(2.))
        .gap(px(2.))
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::INPUT))
        .children(options.into_iter().enumerate().map(move |(index, (value, label))| {
            let is_selected = value == selected;
            let on_select = on_select.clone();
            div()
                .id((id, index))
                .px_3()
                .py(px(3.))
                .rounded_sm()
                .text_sm()
                .text_color(rgb(if is_selected { theme::ACCENT_TEXT } else { theme::TEXT }))
                .when(is_selected, |this| this.bg(rgb(theme::ACCENT)))
                .when(enabled && !is_selected, |this| {
                    this.cursor_pointer()
                        .hover_style(|style| style.bg(rgb(theme::BORDER_SUBTLE)))
                        .on_click(move |_: &ClickEvent, window, cx| on_select(value, window, cx))
                })
                .child(label)
        }))
}

/// A single-line text field around `state`, `width` wide or as wide as its
/// container. Shows a red border when `invalid`, and an accent border while
/// it has the keyboard focus.
pub(crate) fn text_field(
    id: impl Into<ElementId>,
    state: &Entity<EditableTextState>,
    width: Option<Pixels>,
    enabled: bool,
    invalid: bool,
    window: &Window,
    cx: &App,
) -> EditableTextElement {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    let border = if invalid {
        theme::ERROR
    } else if focused && enabled {
        theme::ACCENT
    } else {
        theme::BORDER
    };
    text_input(id)
        .state(state.downgrade())
        .accepts_input(enabled)
        .caret_blink_interval_500ms()
        .caret_color(hsla(theme::ACCENT))
        .selection_color(rgba(0x74ade83d).into_color())
        .placeholder_color(rgb(theme::PLACEHOLDER))
        .map(|this| match width {
            Some(width) => this.w(width),
            None => this.w_full().min_w_0(),
        })
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(theme::INPUT))
        .text_sm()
        .text_color(rgb(theme::TEXT))
        .whitespace_nowrap()
        .overflow_x_hidden()
}

/// A button; `primary` ones are filled with the accent color.
pub(crate) fn button(
    id: impl Into<ElementId>,
    label: &'static str,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .text_sm()
        .cursor_pointer()
        .when(primary, |this| {
            this.bg(rgb(theme::ACCENT))
                .border_color(rgb(theme::ACCENT))
                .text_color(rgb(theme::ACCENT_TEXT))
                .hover_style(|style| style.opacity(0.85))
        })
        .when(!primary, |this| {
            this.bg(rgb(theme::INPUT))
                .border_color(rgb(theme::BORDER))
                .text_color(rgb(theme::TEXT))
                .hover_style(|style| style.bg(rgb(theme::BORDER_SUBTLE)))
        })
        .on_click(on_click)
        .child(label)
}

/// A popup below the right edge of the element it is placed in (which must
/// be `relative`), drawn above everything else. Clicking anywhere outside it
/// calls `on_dismiss`.
pub(crate) fn popover(
    content: impl IntoElement,
    on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div().absolute().top_full().right_0().child(deferred(
        anchored()
            .anchor(Anchor::TopRight)
            .snap_to_window_with_margin(px(8.))
            .child(
                // Spacing to the trigger as padding: anchored children must
                // not have margins.
                div().pt_1().child(
                    div()
                        .id("popover")
                        .occlude()
                        // The list in the popup scrolls first (its handler
                        // runs before this one); the page behind must not.
                        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                        .on_mouse_down_out(on_dismiss)
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::SURFACE))
                        .shadow_lg()
                        .child(content),
                ),
            ),
    ))
}
