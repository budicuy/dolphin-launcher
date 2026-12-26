pub mod action_card;
pub mod action_menu;
pub mod button;
pub mod card;
pub mod charts;
pub mod focus;
pub mod gamepad_hint_bar;
pub mod modal;
pub mod radio;
pub mod select_dropdown;
pub mod settings_section;
pub mod slider;
pub mod tab_item;
pub mod text_buffer;
pub mod text_input;
pub mod toggle_switch;
pub mod tokens;
pub mod tooltip;

pub use action_card::ActionCard;
pub use action_menu::{ActionMenu, ActionMenuItem, ActionMenuPanel, compute_menu_anchor};
pub use button::{Button, ButtonSize, ButtonTone};
pub use card::{
    SurfaceBorder, SurfaceCard, SurfaceCardStyle, SurfacePadding, SurfaceRadius, SurfaceTone,
};
pub use charts::{
    ChartGeometry, CircularProgressRing, SpeedChartCanvas, clamp_ring_fraction,
    dispatch_chart_hover, hover_sample_index, MAX_CHART_SAMPLES,
};
pub use focus::{FocusScrollArea, TabActivationMode};
pub use gamepad_hint_bar::{GamepadGlyph, GamepadHint, GamepadHintBar};
pub use modal::{ModalBackdrop, PopupFrame};
pub use radio::RadioItem;
pub use select_dropdown::SelectDropdown;
pub use settings_section::{SettingsRow, SettingsSection};
pub use slider::SteppedSlider;
pub use tab_item::{TabItem, TabItemVariant};
pub use text_buffer::TextBuffer;
pub use text_input::{NumberInput, PathInput, TextInput};
pub use toggle_switch::ToggleSwitch;
pub use tokens::{
    ColorTokens, DesignTokens, MotionTokens, RadiusTokens, RootPalette, ScaleTokens, ThemeEntity,
    ThemeExt, TypographyTokens, init_design_system,
};
pub use tooltip::{TooltipPlacement, TooltipWrapper};

pub use dolphin_i18n::AppLocale;

/// Semantic UI sound cues emitted by reusable controls in `dolphin-components`.
/// Maps 1-to-1 with `dolphin_ui_sfx::UiSfxKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComponentSfxEvent {
    Move,
    Focus,
    Confirm,
    Back,
    Play,
    ToggleOn,
    ToggleOff,
    MenuOpen,
}

/// Callback sink registered by the host shell to forward component SFX to `dolphin-ui-sfx`.
#[derive(Clone)]
pub struct ComponentSfxSink(pub std::sync::Arc<dyn Fn(ComponentSfxEvent) + Send + Sync>);

impl gpui::Global for ComponentSfxSink {}

/// Registers the active global SFX sink for all `dolphin-components` controls.
pub fn register_component_sfx(
    cx: &mut gpui::App,
    sink: std::sync::Arc<dyn Fn(ComponentSfxEvent) + Send + Sync>,
) {
    cx.set_global(ComponentSfxSink(sink));
}

/// Emits a component SFX cue if a host shell registered [`ComponentSfxSink`].
/// Safely no-ops in headless component tests without a host shell.
pub fn emit_component_sfx(cx: &gpui::App, event: ComponentSfxEvent) {
    if let Some(sink) = cx.try_global::<ComponentSfxSink>() {
        (sink.0)(event);
    }
}

/// GPUI global storing the active UI locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActiveLocale(pub AppLocale);

impl gpui::Global for ActiveLocale {}

/// Sets the active UI locale in GPUI global state.
pub fn register_active_locale(cx: &mut gpui::App, locale: AppLocale) {
    cx.set_global(ActiveLocale(locale));
}

/// Uniform hook trait for resolving active locale and localized strings via `cx`.
pub trait LocaleExt {
    fn locale(&self) -> AppLocale;
    fn tr(&self, key: &str) -> &'static str;
    fn tr_or_key(&self, key: &str) -> std::borrow::Cow<'static, str>;
    fn tf(&self, key: &str, args: &[(&str, &str)]) -> String;
}

impl LocaleExt for gpui::App {
    fn locale(&self) -> AppLocale {
        self.try_global::<ActiveLocale>()
            .map(|l| l.0)
            .unwrap_or(AppLocale::EnUs)
    }

    fn tr(&self, key: &str) -> &'static str {
        dolphin_i18n::tr(self.locale(), key)
    }

    fn tr_or_key(&self, key: &str) -> std::borrow::Cow<'static, str> {
        dolphin_i18n::tr_or_key(self.locale(), key)
    }

    fn tf(&self, key: &str, args: &[(&str, &str)]) -> String {
        dolphin_i18n::tf(self.locale(), key, args)
    }
}

#[cfg(test)]
mod tests {
    use gpui::QuitMode;

    use super::{AppLocale, LocaleExt, register_active_locale};

    #[test]
    fn locale_ext_falls_back_to_english_when_global_unset() {
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        assert_eq!(cx.locale(), AppLocale::EnUs);
                        assert_eq!(cx.tr("common.cancel"), "Cancel");
                        assert_eq!(cx.tr_or_key("nonexistent.key"), "nonexistent.key");

                        register_active_locale(cx, AppLocale::IdId);
                        assert_eq!(cx.locale(), AppLocale::IdId);
                        assert_eq!(cx.tr("common.cancel"), "Batal");
                        assert_eq!(
                            cx.tf("home.update_ready_badge", &[("version", "1.2.3")]),
                            "Pembaruan v1.2.3 siap"
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn component_sfx_emits_expected_events_and_respects_guards() {
        use std::sync::{Arc, Mutex};

        use gpui::{
            AnyWindowHandle, AppContext, Bounds, IntoElement, ParentElement, Render, Styled,
            Window, WindowBounds, WindowOptions, div, point, size,
        };

        use crate::{
            Button, ComponentSfxEvent, RadioItem, SelectDropdown, SteppedSlider, ToggleSwitch,
            emit_component_sfx, init_design_system, register_component_sfx,
        };

        struct ControlsHost {
            toggle: gpui::Entity<ToggleSwitch>,
            dropdown: gpui::Entity<SelectDropdown<String>>,
            empty_dropdown: gpui::Entity<SelectDropdown<String>>,
            slider: gpui::Entity<SteppedSlider>,
            radio_selected: bool,
            bounds_map: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<gpui::Pixels>>>>,
        }

        impl ControlsHost {
            fn track(
                &self,
                key: &'static str,
                child: impl IntoElement,
            ) -> impl IntoElement {
                use gpui::{InteractiveElement, StatefulInteractiveElement};
                let map = std::rc::Rc::clone(&self.bounds_map);
                div()
                    .id(key)
                    .on_prepaint(move |info, _, _| {
                        map.borrow_mut().insert(key.to_string(), info.bounds);
                    })
                    .child(child)
            }
        }

        impl Render for ControlsHost {
            fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
                div()
                    .flex()
                    .flex_col()
                    .child(self.toggle.clone())
                    .child(self.dropdown.clone())
                    .child(self.empty_dropdown.clone())
                    .child(self.slider.clone())
                    .child(
                        self.track(
                            "btn_confirm",
                            Button::new("ConfirmBtn")
                                .id("btn_confirm")
                                .on_click(|_, _, _| {}),
                        ),
                    )
                    .child(
                        self.track(
                            "btn_focus",
                            Button::new("FocusBtn")
                                .id("btn_focus")
                                .sfx(Some(ComponentSfxEvent::Focus))
                                .on_click(|_, _, _| {}),
                        ),
                    )
                    .child(
                        self.track(
                            "btn_silent",
                            Button::new("SilentBtn")
                                .id("btn_silent")
                                .silent()
                                .on_click(|_, _, _| {}),
                        ),
                    )
                    .child(
                        self.track(
                            "btn_disabled",
                            Button::new("DisabledBtn")
                                .id("btn_disabled")
                                .disabled(true)
                                .on_click(|_, _, _| {}),
                        ),
                    )
                    .child(
                        self.track(
                            "radio_unsel",
                            RadioItem::new("radio_unsel", "Option A")
                                .selected(false)
                                .on_click(|_, _, _| {}),
                        ),
                    )
                    .child(
                        self.track(
                            "radio_sel",
                            RadioItem::new("radio_sel", "Option B")
                                .selected(self.radio_selected)
                                .on_click(|_, _, _| {}),
                        ),
                    )
                    .child(
                        self.track(
                            "radio_dis",
                            RadioItem::new("radio_dis", "Option C")
                                .selected(false)
                                .disabled(true)
                                .on_click(|_, _, _| {}),
                        ),
                    )
            }
        }

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                init_design_system(cx);
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        // Safe no-op before sink registration.
                        emit_component_sfx(cx, ComponentSfxEvent::Confirm);

                        let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                        let sink_events = Arc::clone(&events);
                        register_component_sfx(
                            cx,
                            Arc::new(move |ev| {
                                sink_events.lock().unwrap().push(ev);
                            }),
                        );

                        let take_events = || {
                            let mut guard = events.lock().unwrap();
                            std::mem::take(&mut *guard)
                        };

                        let s = crate::DesignTokens::default().scale;
                        let window = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(s.pixels(600.0), s.pixels(500.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                |_, cx| {
                                    let toggle = cx.new(|_| ToggleSwitch::new(false));
                                    let dropdown = cx.new(|cx| {
                                        SelectDropdown::new(
                                            vec!["A".to_string(), "B".to_string()],
                                            |v| v.clone().into(),
                                            cx,
                                        )
                                    });
                                    let empty_dropdown = cx.new(|cx| {
                                        SelectDropdown::new(
                                            Vec::<String>::new(),
                                            |v| v.clone().into(),
                                            cx,
                                        )
                                    });
                                    let slider = cx.new(|_| {
                                        SteppedSlider::new("sfx_sl", 50, 150, 10, 100, 100)
                                    });
                                    cx.new(|_| ControlsHost {
                                        toggle,
                                        dropdown,
                                        empty_dropdown,
                                        slider,
                                        radio_selected: true,
                                        bounds_map: std::rc::Rc::new(std::cell::RefCell::new(
                                            std::collections::HashMap::new(),
                                        )),
                                    })
                                },
                            )
                            .expect("open window");

                        // ToggleSwitch: toggle emits On/Off; set_checked & disabled are silent.
                        let _ = window.update(cx, |host, window, cx| {
                            host.toggle.update(cx, |t, cx| {
                                t.toggle(window, cx);
                                t.toggle(window, cx);
                                t.set_checked(true, window, cx);
                                t.set_disabled(true, cx);
                                t.toggle(window, cx);
                            });
                        });
                        assert_eq!(
                            take_events(),
                            vec![ComponentSfxEvent::ToggleOn, ComponentSfxEvent::ToggleOff]
                        );

                        // SelectDropdown: open once, move bounds silent, select confirms, empty confirms back, close silent.
                        let _ = window.update(cx, |host, window, cx| {
                            host.dropdown.update(cx, |dd, cx| {
                                dd.open_menu(cx);
                                dd.open_menu(cx);
                                assert!(dd.move_highlight(-1, cx)); // clamped at 0
                                assert!(dd.move_highlight(1, cx)); // 0 -> 1
                                assert!(dd.move_highlight(1, cx)); // clamped at 1
                                let _ = dd.confirm_highlighted(window, cx);
                                dd.toggle_open(cx); // open
                                dd.toggle_open(cx); // close
                                dd.open_menu(cx);
                                dd.close(cx); // programmatic close is silent
                            });
                            host.empty_dropdown.update(cx, |dd, cx| {
                                dd.open_menu(cx);
                                let _ = dd.confirm_highlighted(window, cx);
                            });
                        });
                        assert_eq!(
                            take_events(),
                            vec![
                                ComponentSfxEvent::MenuOpen,
                                ComponentSfxEvent::Focus,
                                ComponentSfxEvent::Confirm,
                                ComponentSfxEvent::MenuOpen,
                                ComponentSfxEvent::Back,
                                ComponentSfxEvent::MenuOpen,
                                ComponentSfxEvent::MenuOpen,
                                ComponentSfxEvent::Back,
                            ]
                        );

                        // Draw so interactive bounds exist, then click buttons & radios via prepaint bounds.
                        let any_window: AnyWindowHandle = window.into();
                        any_window
                            .update(cx, |_root, window, cx| {
                                let _ = window.draw(cx);
                            })
                            .expect("draw");

                        let bounds_map = std::rc::Rc::clone(&window.read(cx).expect("read host").bounds_map);
                        let click_center = |cx: &mut gpui::App, id: &str| {
                            let bounds = *bounds_map.borrow().get(id).expect("element bounds");
                            let center = point(bounds.center().x, bounds.center().y);
                            any_window
                                .update(cx, |_root, window, cx| {
                                    window.dispatch_event(
                                        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                                            button: gpui::MouseButton::Left,
                                            position: center,
                                            modifiers: gpui::Modifiers::default(),
                                            click_count: 1,
                                            first_mouse: false,
                                        }),
                                        cx,
                                    );
                                    window.dispatch_event(
                                        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                            button: gpui::MouseButton::Left,
                                            position: center,
                                            modifiers: gpui::Modifiers::default(),
                                            click_count: 1,
                                        }),
                                        cx,
                                    );
                                })
                                .expect("dispatch click");
                        };

                        // Slider step_by & throttle unit check (buttons emit Focus via Button::sfx).
                        let _ = window.update(cx, |host, _window, cx| {
                            host.slider.update(cx, |sl, cx| {
                                sl.step_by(-1, cx);
                                sl.step_by(1, cx);
                                let now = std::time::Instant::now();
                                assert!(sl.can_emit_step_sfx(now));
                                assert!(!sl.can_emit_step_sfx(now + std::time::Duration::from_millis(20)));
                                assert!(sl.can_emit_step_sfx(now + std::time::Duration::from_millis(70)));
                            });
                        });
                        // Direct step_by stays silent (no double-SFX when clicked via Button).
                        assert!(take_events().is_empty());

                        // Button defaults, overrides, silent, disabled.
                        click_center(cx, "btn_confirm");
                        click_center(cx, "btn_focus");
                        click_center(cx, "btn_silent");
                        click_center(cx, "btn_disabled");
                        assert_eq!(
                            take_events(),
                            vec![ComponentSfxEvent::Confirm, ComponentSfxEvent::Focus]
                        );

                        // RadioItem: unselected emits Confirm; selected and disabled emit nothing.
                        click_center(cx, "radio_unsel");
                        click_center(cx, "radio_sel");
                        click_center(cx, "radio_dis");
                        assert_eq!(take_events(), vec![ComponentSfxEvent::Confirm]);

                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
