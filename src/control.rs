//! The settings window: the field for new numbers at the top, below it all
//! settings on one page. Every change applies (and is saved) immediately.
//! Fonts and colors are chosen in popups.

use std::{cmp::Ordering, rc::Rc, time::Duration};

use gpui::{
    AnyElement, App, Bounds, Context, DisplayId, Entity, FocusHandle, Focusable, MouseDownEvent,
    Pixels, Render, SharedString, Subscription, Task, WeakEntity, Window, div, prelude::*, px,
    rgb, rgba, uniform_list,
};
use gpui_ce_elements::editable_text::{
    EditableTextState, StringStorage, TextChanged,
    actions::{Enter, Escape},
};

use crate::{
    color_wheel::{color_picker, format_hex, parse_hex},
    display::StatusDisplay,
    settings::{AppSettings, HistoryColorMethod, NumberType, UI_FONT_NAME},
    ui::{self, theme},
};

/// A setting entered as a whole number.
struct FieldSpec {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    /// Shown after the field, e.g. "px"
    unit: &'static str,
    min: u64,
    max: u64,
    get: fn(&AppSettings) -> u64,
    set: fn(&mut AppSettings, u64),
    /// Whether the setting has an effect with the other settings as they are
    enabled: fn(&AppSettings) -> bool,
}

fn always(_: &AppSettings) -> bool {
    true
}
fn animation_on(settings: &AppSettings) -> bool {
    settings.appear_animation_enabled
}

const CURRENT_NUMBER_SIZE: FieldSpec = FieldSpec {
    id: "current_number_size",
    title: "Größe",
    description: "Schriftgröße der aktuellen Nummer bei voller Fensterbreite. In schmaleren \
                  Fenstern wird sie entsprechend kleiner.",
    unit: "px",
    min: 8,
    max: 2000,
    get: |s| s.current_number_size.into(),
    set: |s, v| s.current_number_size = v as u32,
    enabled: always,
};
const APPEAR_PEAK: FieldSpec = FieldSpec {
    id: "appear_peak",
    title: "Größte Größe",
    description: "Wie groß eine neue Nummer beim Erscheinen höchstens wird, im Verhältnis zu \
                  ihrer normalen Größe.",
    unit: "%",
    min: 100,
    max: 1000,
    get: |s| (s.appear_peak_scale * 100.0).round() as u64,
    set: |s, v| s.appear_peak_scale = v as f32 / 100.0,
    enabled: animation_on,
};
const APPEAR_GROW: FieldSpec = FieldSpec {
    id: "appear_grow",
    title: "Dauer: Vergrößern",
    description: "Wie lange die Nummer braucht, um von nichts auf die größte Größe zu wachsen.",
    unit: "ms",
    min: 0,
    max: 10_000,
    get: |s| s.appear_grow_duration.into(),
    set: |s, v| s.appear_grow_duration = v as u32,
    enabled: animation_on,
};
const APPEAR_HOLD: FieldSpec = FieldSpec {
    id: "appear_hold",
    title: "Dauer: Halten",
    description: "Wie lange die Nummer in ihrer größten Größe stehen bleibt.",
    unit: "ms",
    min: 0,
    max: 60_000,
    get: |s| s.appear_hold_duration.into(),
    set: |s, v| s.appear_hold_duration = v as u32,
    enabled: animation_on,
};
const APPEAR_SETTLE: FieldSpec = FieldSpec {
    id: "appear_settle",
    title: "Dauer: Verkleinern",
    description: "Wie lange die Nummer danach braucht, um auf ihre normale Größe zu schrumpfen.",
    unit: "ms",
    min: 0,
    max: 10_000,
    get: |s| s.appear_settle_duration.into(),
    set: |s, v| s.appear_settle_duration = v as u32,
    enabled: animation_on,
};
const DEMOTION_SECONDS: FieldSpec = FieldSpec {
    id: "demotion_seconds",
    title: "Nach",
    description: "Wie lange eine neue Nummer als aktuelle Nummer stehen bleibt, bevor sie in den \
                  Verlauf wandert.",
    unit: "s",
    min: 1,
    max: 86_400,
    get: |s| s.demotion_timer_duration.div_ceil(1000),
    set: |s, v| s.demotion_timer_duration = v * 1000,
    enabled: |s| s.demotion_timer_enabled,
};
const HISTORY_LENGTH: FieldSpec = FieldSpec {
    id: "history_length",
    title: "Anzahl",
    description: "Wie viele frühere Nummern der Verlauf zeigt. Ältere fallen heraus.",
    unit: "",
    min: 1,
    max: 50,
    get: |s| s.history_length as u64,
    set: |s, v| s.history_length = v as usize,
    enabled: always,
};
const HISTORY_MAX_SIZE: FieldSpec = FieldSpec {
    id: "history_max_size",
    title: "Größte Schriftgröße",
    description: "Schriftgröße der Nummern im Verlauf. Bei vielen Einträgen werden sie kleiner, \
                  damit alle hineinpassen.",
    unit: "px",
    min: 8,
    max: 2000,
    get: |s| s.history_max_size.into(),
    set: |s, v| s.history_max_size = v as u32,
    enabled: always,
};
const HISTORY_GAP: FieldSpec = FieldSpec {
    id: "history_gap",
    title: "Abstand",
    description: "Abstand zwischen zwei Nummern im Verlauf.",
    unit: "px",
    min: 0,
    max: 1000,
    get: |s| s.history_entry_gap.into(),
    set: |s, v| s.history_entry_gap = v as u32,
    enabled: always,
};

const LABEL_SIZE: FieldSpec = FieldSpec {
    id: "label_size",
    title: "Größe",
    description: "Schriftgröße der Überschriften „Now starting:“ und „Recently played:“.",
    unit: "px",
    min: 6,
    max: 500,
    get: |s| s.label_size.into(),
    set: |s, v| s.label_size = v as u32,
    enabled: always,
};

const FIELDS: [&FieldSpec; 10] = [
    &LABEL_SIZE,
    &CURRENT_NUMBER_SIZE,
    &APPEAR_PEAK,
    &APPEAR_GROW,
    &APPEAR_HOLD,
    &APPEAR_SETTLE,
    &DEMOTION_SECONDS,
    &HISTORY_LENGTH,
    &HISTORY_MAX_SIZE,
    &HISTORY_GAP,
];


/// A color setting.
struct ColorSpec {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    /// Has no effect with the embedded color font, which brings its own colors
    unused_with_color_font: bool,
    get: fn(&AppSettings) -> u32,
    set: fn(&mut AppSettings, u32),
}

/// Index of the heading color in COLORS; it has its own section.
const LABEL_COLOR: usize = 3;

const COLORS: [ColorSpec; 4] = [
    ColorSpec {
        id: "window_bg_color",
        title: "Hintergrund",
        description: "Hintergrundfarbe des Anzeigefensters.",
        unused_with_color_font: false,
        get: |s| s.window_bg_color,
        set: |s, c| s.window_bg_color = c,
    },
    ColorSpec {
        id: "divider_color",
        title: "Trennlinie",
        description: "Farbe der Linie zwischen aktueller Nummer und Verlauf.",
        unused_with_color_font: false,
        get: |s| s.divider_color,
        set: |s, c| s.divider_color = c,
    },
    ColorSpec {
        id: "number_color",
        title: "Schrift",
        description: "Farbe der Nummern.",
        unused_with_color_font: true,
        get: |s| s.number_color,
        set: |s, c| s.number_color = c,
    },
    ColorSpec {
        id: "label_color",
        title: "Farbe",
        description: "Farbe der Überschriften „Now starting:“ und „Recently played:“.",
        unused_with_color_font: false,
        get: |s| s.label_color,
        set: |s, c| s.label_color = c,
    },
];

struct NumberField {
    spec: &'static FieldSpec,
    state: Entity<EditableTextState>,
    invalid: bool,
}

/// What happened to the last number entered, shown below the field.
enum Feedback {
    Shown(NumberType),
    Error(&'static str),
}

/// The popups of the window; at most one is open.
#[derive(Clone, Copy, PartialEq)]
enum Popup {
    Font,
    /// The color picker for `COLORS[index]`
    Color(usize),
}

/// A line of the font list.
#[derive(Clone)]
enum FontEntry {
    /// The font that comes with the program
    Embedded,
    /// The heading above the installed fonts
    InstalledHeading,
    Installed(SharedString),
}

/// Height of a line in the font list; the list needs equal heights.
const FONT_ROW_HEIGHT: f32 = 30.0;

/// The largest size of the display arrangement picture.
const DISPLAY_MAP_WIDTH: f32 = 560.0;
const DISPLAY_MAP_HEIGHT: f32 = 200.0;

/// The connected displays and where they are, to notice changes.
fn display_layout(cx: &App) -> Vec<(DisplayId, Bounds<Pixels>)> {
    cx.displays()
        .iter()
        .map(|display| (display.id(), display.bounds()))
        .collect()
}

pub(crate) struct ControlPanel {
    settings: Entity<AppSettings>,
    display: WeakEntity<StatusDisplay>,
    number_input: Entity<EditableTextState>,
    feedback: Option<Feedback>,
    fields: Vec<NumberField>,
    /// The fonts installed on this computer, sorted, without the embedded one
    installed_fonts: Rc<Vec<SharedString>>,
    /// Search field of the font popup
    font_search: Entity<EditableTextState>,
    /// Hex field of the color popup
    hex_input: Entity<EditableTextState>,
    hex_invalid: bool,
    popup: Option<Popup>,
    /// The popup whose button is under the mouse. A click there toggles the
    /// popup itself, so the click-outside handler must leave it alone.
    hovered_trigger: Option<Popup>,
    save_error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
    /// Redraws the display picture when displays are connected, removed or
    /// rearranged
    _display_watch: Task<()>,
}

impl ControlPanel {
    pub(crate) fn new(
        settings: Entity<AppSettings>,
        display: WeakEntity<StatusDisplay>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = vec![cx.observe(&settings, |_, _, cx| cx.notify())];
        // The miniature of the number display follows it.
        if let Some(display) = display.upgrade() {
            subscriptions.push(cx.observe(&display, |_, _, cx| cx.notify()));
        }
        // There is no notification for display changes, so look every two
        // seconds.
        let display_watch = cx.spawn(async move |this, cx| {
            let mut known = Vec::new();
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let updated = this.update(cx, |_, cx| {
                    let layout = display_layout(cx);
                    if layout != known {
                        known = layout;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        });
        let current = settings.read(cx).clone();
        let text_state = |text: String, cx: &mut Context<Self>| {
            cx.new(|cx| EditableTextState::new(StringStorage::from(text), cx))
        };

        let number_input = text_state(String::new(), cx);
        subscriptions.push(cx.subscribe(&number_input, |this, input, _: &TextChanged, cx| {
            // Only digits; anything else typed or pasted is dropped.
            if keep_digits(&input, cx) {
                this.feedback = None;
                cx.notify();
            }
        }));

        let fields = FIELDS
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let state = text_state((spec.get)(&current).to_string(), cx);
                subscriptions.push(cx.subscribe(&state, move |this, state, _: &TextChanged, cx| {
                    if keep_digits(&state, cx) {
                        this.field_changed(index, &state, cx);
                    }
                }));
                NumberField {
                    spec,
                    state,
                    invalid: false,
                }
            })
            .collect();

        let font_search = text_state(String::new(), cx);
        subscriptions.push(cx.subscribe(&font_search, |_, _, _: &TextChanged, cx| cx.notify()));

        let hex_input = text_state(String::new(), cx);
        subscriptions.push(cx.subscribe(&hex_input, |this, input, _: &TextChanged, cx| {
            this.hex_changed(&input, cx);
        }));

        let mut installed_fonts: Vec<SharedString> = cx
            .text_system()
            .all_font_names()
            .into_iter()
            .filter(|name| name != UI_FONT_NAME && !name.starts_with('.'))
            .map(SharedString::from)
            .collect();
        installed_fonts.sort_by_cached_key(|name| name.to_lowercase());
        installed_fonts.dedup();

        // The number field has the keyboard from the start.
        let focus = number_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);

        Self {
            settings,
            display,
            number_input,
            feedback: None,
            fields,
            installed_fonts: Rc::new(installed_fonts),
            font_search,
            hex_input,
            hex_invalid: false,
            popup: None,
            hovered_trigger: None,
            save_error: None,
            _subscriptions: subscriptions,
            _display_watch: display_watch,
        }
    }

    /// Applies `update` to the settings and saves them.
    fn change(&mut self, cx: &mut Context<Self>, update: impl FnOnce(&mut AppSettings)) {
        self.settings.update(cx, |settings, cx| {
            update(settings);
            cx.notify();
        });
        self.save_error = self.settings.read(cx).save().err().map(|error| {
            format!("Die Einstellungen konnten nicht gespeichert werden ({error}).").into()
        });
        cx.notify();
    }

    fn field_changed(
        &mut self,
        index: usize,
        state: &Entity<EditableTextState>,
        cx: &mut Context<Self>,
    ) {
        let spec = self.fields[index].spec;
        let value = state
            .read(cx)
            .as_str()
            .parse::<u64>()
            .ok()
            .filter(|value| (spec.min..=spec.max).contains(value));
        self.fields[index].invalid = value.is_none();
        if let Some(value) = value {
            self.change(cx, |settings| (spec.set)(settings, value));
        }
        cx.notify();
    }

    /// Takes a color typed or pasted into the hex field over.
    fn hex_changed(&mut self, input: &Entity<EditableTextState>, cx: &mut Context<Self>) {
        let Some(Popup::Color(index)) = self.popup else {
            return;
        };
        let spec = &COLORS[index];
        let text = input.read(cx).as_str().to_owned();
        let color = parse_hex(&text);
        self.hex_invalid = color.is_none() && !text.trim().is_empty();
        if let Some(color) = color
            && color != (spec.get)(self.settings.read(cx))
        {
            let set = spec.set;
            self.change(cx, |settings| set(settings, color));
        }
        cx.notify();
    }

    /// Opens `popup` and gives its text field the keyboard.
    fn open_popup(&mut self, popup: Popup, window: &mut Window, cx: &mut Context<Self>) {
        self.popup = Some(popup);
        let field = match popup {
            Popup::Font => {
                self.font_search.update(cx, |search, cx| search.emplace("", cx));
                &self.font_search
            }
            Popup::Color(index) => {
                let hex = format_hex((COLORS[index].get)(self.settings.read(cx)));
                self.hex_input.update(cx, |input, cx| input.emplace(&hex, cx));
                self.hex_invalid = false;
                &self.hex_input
            }
        };
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Closes the open popup; the keyboard goes back to the number field.
    fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup.take().is_some() {
            let focus = self.number_input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    fn toggle_popup(&mut self, popup: Popup, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup == Some(popup) {
            self.close_popup(window, cx);
        } else {
            self.open_popup(popup, window, cx);
        }
    }

    /// The handler for clicks outside the open popup.
    fn dismiss_listener(
        &self,
        popup: Popup,
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let panel = cx.entity().downgrade();
        move |_, window, cx| {
            let _ = panel.update(cx, |this, cx| {
                if this.popup == Some(popup) && this.hovered_trigger != Some(popup) {
                    this.close_popup(window, cx);
                }
            });
        }
    }

    fn select_font(&mut self, font: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.change(cx, |settings| settings.font = font.to_string());
        self.close_popup(window, cx);
    }

    /// Shows the entered number on the display and empties the field.
    fn submit_number(&mut self, cx: &mut Context<Self>) {
        let text = self.number_input.read(cx).as_str().to_owned();
        if text.is_empty() {
            self.feedback = Some(Feedback::Error("Bitte zuerst eine Nummer eingeben."));
        } else if let Ok(number) = text.parse::<NumberType>() {
            let shown = self
                .display
                .update(cx, |display, cx| display.show_number(number, cx));
            self.feedback = Some(match shown {
                Ok(()) => Feedback::Shown(number),
                Err(_) => Feedback::Error("Das Anzeigefenster ist nicht mehr offen."),
            });
            self.number_input
                .update(cx, |input, cx| input.emplace("", cx));
        } else {
            self.feedback = Some(Feedback::Error("Diese Nummer ist zu lang."));
        }
        cx.notify();
    }

    fn number_card(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let feedback = match &self.feedback {
            Some(Feedback::Shown(number)) => {
                ui::hint(format!("Angezeigt: {number}"), theme::SUCCESS)
            }
            Some(Feedback::Error(message)) => ui::hint(*message, theme::ERROR),
            None => ui::hint(
                "Mit Enter oder „Anzeigen“ bestätigen. Die bisherige Nummer wandert in den Verlauf.",
                theme::TEXT_MUTED,
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .bg(rgb(theme::SURFACE))
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT))
                    .child("Neue Nummer"),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    // Enter is caught before the field sees it: a single-line
                    // field would just ignore it.
                    .capture_action(cx.listener(|this, _: &Enter, _, cx| {
                        this.submit_number(cx);
                        cx.stop_propagation();
                    }))
                    .child(
                        div().flex_1().min_w_0().child(
                            ui::text_field(
                                "new_number",
                                &self.number_input,
                                None,
                                true,
                                matches!(self.feedback, Some(Feedback::Error(_))),
                                window,
                                cx,
                            )
                            .placeholder("z. B. 42"),
                        ),
                    )
                    .child(ui::button(
                        "show_number",
                        "Anzeigen",
                        true,
                        cx.listener(|this, _, _, cx| this.submit_number(cx)),
                    )),
            )
            .child(feedback)
    }

    /// The "Standard" button of a row, if the setting is `customized`;
    /// clicking it runs `reset`.
    fn reset(
        &self,
        id: &'static str,
        customized: bool,
        reset: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        customized.then(|| {
            ui::reset_button(
                SharedString::from(format!("reset_{id}")),
                cx.listener(move |this, _, _, cx| reset(this, cx)),
            )
        })
    }

    fn number_row(
        &self,
        spec: &'static FieldSpec,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let index = self
            .fields
            .iter()
            .position(|field| std::ptr::eq(field.spec, spec))
            .expect("every FieldSpec has a field");
        let field = &self.fields[index];
        let settings = self.settings.read(cx);
        let enabled = (spec.enabled)(settings);
        let default = (spec.get)(&AppSettings::default());
        let reset = self.reset(
            spec.id,
            field.invalid || (spec.get)(settings) != default,
            move |this, cx| {
                this.change(cx, |settings| (spec.set)(settings, default));
                this.fields[index].invalid = false;
                let state = this.fields[index].state.clone();
                state.update(cx, |state, cx| state.emplace(&default.to_string(), cx));
            },
            cx,
        );
        let description: SharedString = if field.invalid {
            format!(
                "{} Bitte eine Zahl von {} bis {} eingeben.",
                spec.description, spec.min, spec.max
            )
            .into()
        } else {
            spec.description.into()
        };
        ui::setting_row(
            spec.title,
            description,
            enabled,
            reset,
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::text_field(
                    spec.id,
                    &field.state,
                    Some(px(88.)),
                    enabled,
                    field.invalid,
                    window,
                    cx,
                ))
                .child(
                    div()
                        .w(px(20.))
                        .text_sm()
                        .text_color(rgb(theme::TEXT_MUTED))
                        .child(spec.unit),
                ),
        )
        .into_any_element()
    }

    fn switch_row(
        &self,
        id: &'static str,
        title: &'static str,
        description: &'static str,
        get: fn(&AppSettings) -> bool,
        set: fn(&mut AppSettings, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let checked = get(self.settings.read(cx));
        let default = get(&AppSettings::default());
        let reset = self.reset(
            id,
            checked != default,
            move |this, cx| this.change(cx, |settings| set(settings, default)),
            cx,
        );
        ui::setting_row(
            title,
            description,
            true,
            reset,
            ui::switch(
                id,
                checked,
                true,
                cx.listener(move |this, checked: &bool, _, cx| {
                    let checked = *checked;
                    this.change(cx, |settings| set(settings, checked));
                }),
            )
            .aria_label(title),
        )
        .into_any_element()
    }

    /// A button showing `content` that opens `popup`. `popover` is the
    /// popup's content, built by the caller only while it is open.
    fn popup_trigger(
        &self,
        popup: Popup,
        id: impl Into<gpui::ElementId>,
        enabled: bool,
        content: impl IntoElement,
        popover: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let open = self.popup == Some(popup);
        let popover = popover
            .filter(|_| open)
            .map(|popover| ui::popover(popover, self.dismiss_listener(popup, cx)));
        div()
            .relative()
            .child(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if open { theme::ACCENT } else { theme::BORDER }))
                    .bg(rgb(theme::INPUT))
                    .when(enabled, |this| {
                        this.cursor_pointer()
                            .hover_style(|style| style.bg(rgb(theme::BORDER_SUBTLE)))
                            .on_hover(cx.listener(move |this, hovered: &bool, _, _| {
                                if *hovered {
                                    this.hovered_trigger = Some(popup);
                                } else if this.hovered_trigger == Some(popup) {
                                    this.hovered_trigger = None;
                                }
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_popup(popup, window, cx)
                            }))
                    })
                    .child(content),
            )
            .children(popover)
    }

    /// The display arrangement, to scale, with a miniature of the number
    /// display on the display showing it. Clicking another display moves
    /// the number display there (or opens it there, if it was closed).
    fn display_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut displays = cx.displays();
        // Numbered from left to right, then top to bottom.
        displays.sort_by(|a, b| {
            let (a, b) = (a.bounds().origin, b.bounds().origin);
            (a.x, a.y).partial_cmp(&(b.x, b.y)).unwrap_or(Ordering::Equal)
        });
        let primary = cx.primary_display().map(|display| display.id());
        let current = crate::current_display(cx);
        let settings = self.settings.read(cx).clone();
        let status = self.display.upgrade();

        let Some(all) = displays
            .iter()
            .map(|display| display.bounds())
            .reduce(|a, b| a.union(&b))
        else {
            return ui::hint("Es wurde kein Bildschirm gefunden.", theme::ERROR).into_any_element();
        };
        let all_width = f32::from(all.size.width).max(1.0);
        let all_height = f32::from(all.size.height).max(1.0);
        let scale = (DISPLAY_MAP_WIDTH / all_width).min(DISPLAY_MAP_HEIGHT / all_height);
        // Space between neighbouring displays, so their edges stay visible.
        let gap = 3.0;
        let describe = |index: usize, display: &dyn gpui::PlatformDisplay| {
            let size = display.bounds().size;
            format!(
                "Bildschirm {}: {} × {}{}",
                index + 1,
                f32::from(size.width).round(),
                f32::from(size.height).round(),
                if Some(display.id()) == primary { " (Hauptbildschirm)" } else { "" }
            )
        };

        let rects = displays.iter().enumerate().map(|(index, display)| {
            let bounds = display.bounds();
            let width = f32::from(bounds.size.width) * scale - 2.0 * gap;
            let height = f32::from(bounds.size.height) * scale - 2.0 * gap;
            let rect = div()
                .id(("display", index))
                .absolute()
                .left(px(f32::from(bounds.origin.x - all.origin.x) * scale + gap))
                .top(px(f32::from(bounds.origin.y - all.origin.y) * scale + gap))
                .w(px(width))
                .h(px(height))
                .rounded_md()
                .overflow_hidden();
            if Some(display.id()) == current {
                // The border takes 2 px on each side of the miniature.
                let mirror_scale = (width - 4.0) / f32::from(bounds.size.width).max(1.0);
                let number_size = px(settings.current_number_size as f32 * mirror_scale);
                rect.border_2()
                    .border_color(rgb(theme::ACCENT))
                    .children(status.as_ref().map(|status| {
                        div()
                            .size_full()
                            .child(status.read(cx).content(
                                &settings,
                                mirror_scale,
                                number_size,
                                px(height - 4.0),
                            ))
                    }))
                    .child(
                        div()
                            .absolute()
                            .top_1()
                            .left_1()
                            .px_1()
                            .rounded_sm()
                            .bg(rgb(theme::ACCENT))
                            .text_xs()
                            .text_color(rgb(theme::ACCENT_TEXT))
                            .child((index + 1).to_string()),
                    )
                    .into_any_element()
            } else {
                let id = display.id();
                let size = bounds.size;
                rect.border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::INPUT))
                    .cursor_pointer()
                    .hover_style(|style| style.border_color(rgb(theme::ACCENT)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        // After this click is handled: it reopens windows.
                        cx.defer(move |cx| crate::move_display_window(id, cx));
                    }))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_lg()
                            .text_color(rgb(theme::TEXT))
                            .child((index + 1).to_string()),
                    )
                    .child(div().text_xs().text_color(rgb(theme::TEXT_MUTED)).child(format!(
                        "{} × {}",
                        f32::from(size.width).round(),
                        f32::from(size.height).round()
                    )))
                    .into_any_element()
            }
        });

        let caption = match displays
            .iter()
            .enumerate()
            .find(|(_, display)| Some(display.id()) == current)
        {
            Some((index, display)) => ui::hint(
                format!("Die Anzeige ist auf {}.", describe(index, display.as_ref())),
                theme::TEXT_MUTED,
            ),
            None => ui::hint(
                "Die Anzeige ist geschlossen. Einen Bildschirm anklicken, um sie dort zu öffnen.",
                theme::ERROR,
            ),
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .px_4()
            .py_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().text_color(rgb(theme::TEXT)).child("Anzeige-Bildschirm"))
                    .child(div().text_xs().text_color(rgb(theme::TEXT_MUTED)).child(
                        "So sind die Bildschirme angeordnet. Der blau umrandete zeigt die \
                         Nummern, mit einer verkleinerten Vorschau. Ein Klick auf einen anderen \
                         Bildschirm verschiebt die Anzeige dorthin.",
                    )),
            )
            .child(
                div().flex().justify_center().child(
                    div()
                        .relative()
                        .w(px(all_width * scale))
                        .h(px(all_height * scale))
                        .children(rects),
                ),
            )
            .child(caption)
            .into_any_element()
    }

    /// The lines of the font list matching the search text.
    fn font_entries(&self, cx: &App) -> Vec<FontEntry> {
        let query = self.font_search.read(cx).as_str().trim().to_lowercase();
        let matches = |name: &str| name.to_lowercase().contains(&query);
        let mut entries = Vec::new();
        if matches(UI_FONT_NAME) {
            entries.push(FontEntry::Embedded);
        }
        let installed: Vec<FontEntry> = self
            .installed_fonts
            .iter()
            .filter(|name| matches(name))
            .map(|name| FontEntry::Installed(name.clone()))
            .collect();
        if !installed.is_empty() {
            entries.push(FontEntry::InstalledHeading);
            entries.extend(installed);
        }
        entries
    }

    /// The font popup: a search field and the list of fonts, each shown in
    /// itself; the embedded font first.
    fn font_popover(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let entries = Rc::new(self.font_entries(cx));
        let current: SharedString = self.settings.read(cx).font.clone().into();
        let panel = cx.entity().downgrade();
        let first_font = entries.iter().find_map(|entry| match entry {
            FontEntry::Embedded => Some(SharedString::from(UI_FONT_NAME)),
            FontEntry::Installed(name) => Some(name.clone()),
            FontEntry::InstalledHeading => None,
        });

        let list = if entries.is_empty() {
            div()
                .h(px(FONT_ROW_HEIGHT))
                .flex()
                .items_center()
                .px_2()
                .child(ui::hint("Keine passende Schrift gefunden.", theme::TEXT_MUTED))
                .into_any_element()
        } else {
            let count = entries.len();
            uniform_list("fonts", count, move |range, _, _| {
                range
                    .map(|index| font_row(index, &entries[index], &current, panel.clone()))
                    .collect::<Vec<_>>()
            })
            .w_full()
            .h(px(FONT_ROW_HEIGHT * count.min(10) as f32))
            .into_any_element()
        };

        div()
            .w(px(300.))
            .flex()
            .flex_col()
            .gap_2()
            // Enter takes the first match.
            .capture_action(cx.listener(move |this, _: &Enter, window, cx| {
                if let Some(font) = first_font.clone() {
                    this.select_font(font, window, cx);
                }
                cx.stop_propagation();
            }))
            .child(
                ui::text_field("font_search", &self.font_search, None, true, false, window, cx)
                    .placeholder("Schrift suchen …"),
            )
            .child(list)
            .into_any_element()
    }

    fn font_setting_row(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let font = self.settings.read(cx).font.clone();
        let available =
            font == UI_FONT_NAME || self.installed_fonts.iter().any(|name| *name == font);
        let description = if available {
            "Schrift der Nummern. Empfohlen ist die mitgelieferte Schrift „Nabla“; jede auf dem \
             PC installierte Schrift geht auch."
        } else {
            "Diese Schrift ist auf diesem PC nicht installiert, daher wird eine Ersatzschrift \
             verwendet. Bitte eine andere wählen."
        };
        let popover = (self.popup == Some(Popup::Font)).then(|| self.font_popover(window, cx));
        let reset = self.reset(
            "font",
            font != AppSettings::default().font,
            |this, cx| this.change(cx, |settings| settings.font = AppSettings::default().font),
            cx,
        );
        ui::setting_row(
            "Schriftart",
            description,
            true,
            reset,
            self.popup_trigger(
                Popup::Font,
                "font",
                true,
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(150.))
                            .overflow_x_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_sm()
                            .font_family(font.clone())
                            .text_color(rgb(if available { theme::TEXT } else { theme::ERROR }))
                            .child(font),
                    )
                    .child(div().text_xs().text_color(rgb(theme::TEXT_MUTED)).child("▼")),
                popover,
                cx,
            ),
        )
        .into_any_element()
    }

    /// The row of the color `COLORS[index]`; its button opens the picker.
    fn color_row(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let spec = &COLORS[index];
        let settings = self.settings.read(cx);
        let color = (spec.get)(settings);
        let enabled = !(spec.unused_with_color_font && settings.font == UI_FONT_NAME);
        let popup = Popup::Color(index);
        let description: SharedString = if enabled {
            spec.description.into()
        } else {
            format!(
                "{} Ohne Wirkung bei „{UI_FONT_NAME}“: die Farbschrift bringt ihre eigenen \
                 Farben mit.",
                spec.description
            )
            .into()
        };
        let default = (spec.get)(&AppSettings::default());
        let set = spec.set;
        let reset = self.reset(
            spec.id,
            color != default,
            move |this, cx| {
                this.change(cx, |settings| set(settings, default));
                if this.popup == Some(popup) {
                    let hex = format_hex(default);
                    this.hex_input.update(cx, |input, cx| input.emplace(&hex, cx));
                    this.hex_invalid = false;
                }
            },
            cx,
        );
        let popover = (enabled && self.popup == Some(popup))
            .then(|| self.color_popover(index, color, window, cx));
        let swatch = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .size(px(16.))
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(color)),
            )
            .child(
                div()
                    .w(px(64.))
                    .text_sm()
                    .text_color(rgb(theme::TEXT))
                    .child(format_hex(color)),
            );
        ui::setting_row(
            spec.title,
            description,
            enabled,
            reset,
            self.popup_trigger(popup, spec.id, enabled, swatch, popover, cx),
        )
        .into_any_element()
    }

    /// The color popup: wheel, brightness slider and a field for hex codes.
    fn color_popover(
        &self,
        index: usize,
        color: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spec = &COLORS[index];
        let panel = cx.entity().downgrade();
        let set = spec.set;
        let picker = color_picker(
            spec.id,
            color,
            move |color, _, cx| {
                let _ = panel.update(cx, |this, cx| {
                    this.change(cx, |settings| set(settings, color));
                    let hex = format_hex(color);
                    this.hex_input.update(cx, |input, cx| input.emplace(&hex, cx));
                    this.hex_invalid = false;
                });
            },
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(picker)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().text_color(rgb(theme::TEXT_MUTED)).child("Hex"))
                    .child(
                        div().flex_1().min_w_0().child(
                            ui::text_field(
                                "hex",
                                &self.hex_input,
                                None,
                                true,
                                self.hex_invalid,
                                window,
                                cx,
                            )
                            .placeholder("#RRGGBB"),
                        ),
                    ),
            )
            .when(self.hex_invalid, |this| {
                this.child(
                    div()
                        .w(px(176.))
                        .child(ui::hint("Sechs Hex-Ziffern, z. B. #E2E8F0 oder e2e8f0.", theme::ERROR)),
                )
            })
            .into_any_element()
    }
}

/// A line of the font list.
fn font_row(
    index: usize,
    entry: &FontEntry,
    current: &SharedString,
    panel: WeakEntity<ControlPanel>,
) -> AnyElement {
    let row = div()
        .id(("font_row", index))
        .w_full()
        .h(px(FONT_ROW_HEIGHT))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .rounded_md()
        .whitespace_nowrap()
        .overflow_x_hidden();
    let font: SharedString = match entry {
        FontEntry::InstalledHeading => {
            return row
                .pt_2()
                .text_xs()
                .text_color(rgb(theme::TEXT_MUTED))
                .child("Auf diesem PC installiert")
                .into_any_element();
        }
        FontEntry::Embedded => UI_FONT_NAME.into(),
        FontEntry::Installed(name) => name.clone(),
    };
    let selected = font == *current;
    row.cursor_pointer()
        .when(selected, |this| this.bg(rgba(0x74ade833)))
        .hover_style(|style| style.bg(rgb(theme::BORDER_SUBTLE)))
        .on_click({
            let font = font.clone();
            move |_, window, cx| {
                let _ = panel.update(cx, |this, cx| this.select_font(font.clone(), window, cx));
            }
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_x_hidden()
                .text_ellipsis()
                .font_family(font.clone())
                .text_base()
                .text_color(rgb(if selected { theme::ACCENT } else { theme::TEXT }))
                .child(font),
        )
        .when(matches!(entry, FontEntry::Embedded), |this| {
            this.child(
                div()
                    .flex_none()
                    .px_1p5()
                    .rounded_sm()
                    .bg(rgba(0x74ade826))
                    .text_xs()
                    .text_color(rgb(theme::ACCENT))
                    .child("Mitgeliefert · empfohlen"),
            )
        })
        .into_any_element()
}

/// Removes everything but digits from the field. Returns whether the text
/// was clean already; if not, the cleaned text causes another change event.
fn keep_digits(state: &Entity<EditableTextState>, cx: &mut App) -> bool {
    let text = state.read(cx).as_str();
    if text.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    state.update(cx, |state, cx| state.emplace(&digits, cx));
    false
}

impl Focusable for ControlPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.number_input.read(cx).focus_handle(cx)
    }
}

impl Render for ControlPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings.read(cx).clone();

        let display = ui::section("Bildschirm", vec![self.display_section(cx)]);

        let current_number = ui::section(
            "Aktuelle Nummer",
            vec![
                self.number_row(&CURRENT_NUMBER_SIZE, window, cx),
                self.font_setting_row(window, cx),
                self.switch_row(
                    "appear_animation_enabled",
                    "Animation beim Erscheinen",
                    "Eine neue Nummer wächst zuerst über ihre normale Größe hinaus, bleibt kurz \
                     so stehen und schrumpft dann zurück.",
                    |s| s.appear_animation_enabled,
                    |s, on| s.appear_animation_enabled = on,
                    cx,
                ),
                self.number_row(&APPEAR_PEAK, window, cx),
                self.number_row(&APPEAR_GROW, window, cx),
                self.number_row(&APPEAR_HOLD, window, cx),
                self.number_row(&APPEAR_SETTLE, window, cx),
            ],
        );

        let demotion = ui::section(
            "Automatisch in den Verlauf",
            vec![
                self.switch_row(
                    "demotion_timer_enabled",
                    "Automatisch verschieben",
                    "Die aktuelle Nummer wandert nach einer festen Zeit von selbst in den \
                     Verlauf. Sonst bleibt sie stehen, bis die nächste Nummer kommt.",
                    |s| s.demotion_timer_enabled,
                    |s, on| s.demotion_timer_enabled = on,
                    cx,
                ),
                self.number_row(&DEMOTION_SECONDS, window, cx),
            ],
        );

        let history = ui::section(
            "Verlauf",
            vec![
                self.number_row(&HISTORY_LENGTH, window, cx),
                self.number_row(&HISTORY_MAX_SIZE, window, cx),
                self.number_row(&HISTORY_GAP, window, cx),
                ui::setting_row(
                    "Abstufung",
                    "Wie ältere Nummern im Verlauf zurücktreten: gar nicht, über ihre \
                     Helligkeit oder indem sie durchsichtiger werden.",
                    true,
                    self.reset(
                        "history_color_mode",
                        settings.history_color_mode
                            != AppSettings::default().history_color_mode,
                        |this, cx| {
                            this.change(cx, |settings| {
                                settings.history_color_mode =
                                    AppSettings::default().history_color_mode
                            })
                        },
                        cx,
                    ),
                    ui::segmented(
                        "history_color_mode",
                        HistoryColorMethod::ALL.map(|mode| (mode, mode.label())),
                        settings.history_color_mode,
                        true,
                        {
                            let panel = cx.entity().downgrade();
                            move |mode, _, cx| {
                                let _ = panel.update(cx, |this, cx| {
                                    this.change(cx, |settings| settings.history_color_mode = mode)
                                });
                            }
                        },
                    ),
                )
                .into_any_element(),
            ],
        );

        let labels = ui::section(
            "Überschriften",
            vec![
                self.number_row(&LABEL_SIZE, window, cx),
                self.color_row(LABEL_COLOR, window, cx),
            ],
        );

        let colors = ui::section(
            "Farben",
            (0..LABEL_COLOR)
                .map(|index| self.color_row(index, window, cx))
                .collect(),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::BACKGROUND))
            // Escape closes an open popup (before the text field in it sees
            // the key).
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.popup.is_some() {
                    this.close_popup(window, cx);
                    cx.stop_propagation();
                }
            }))
            .text_color(rgb(theme::TEXT))
            .child(
                div()
                    .flex_none()
                    .px_6()
                    .pt_5()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(theme::BORDER_SUBTLE))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Nummernanzeige"),
                    )
                    .child(self.number_card(window, cx)),
            )
            .child(
                div()
                    .id("settings")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px_6()
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(display)
                    .child(labels)
                    .child(current_number)
                    .child(demotion)
                    .child(history)
                    .child(colors)
                    .when_some(self.save_error.clone(), |this, error| {
                        this.child(ui::hint(error, theme::ERROR))
                    })
                    .child(ui::hint(
                        "Änderungen gelten sofort und werden gespeichert. Wird dieses Fenster \
                         geschlossen, beendet sich die Nummernanzeige samt Anzeige.",
                        theme::TEXT_MUTED,
                    )),
            )
    }
}
