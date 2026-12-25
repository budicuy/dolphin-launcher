//! Integration tests verifying `FocusScope` trapping and single-SFX behavior on migrated
//! overlays (`InstallContextMenu`, HUD preview lightbox).

mod common;

use std::sync::{Arc, Mutex};

use dolphin_backend_api::LauncherBackend;
use dolphin_components::focus::{
    FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNode, FocusNodeId, FocusRole,
    FocusScope, FocusScopeId, ScopeLayer, init_focus_engine,
};
use dolphin_components::{ComponentSfxEvent, DesignTokens, init_design_system, register_component_sfx};
use dolphin_domain::InstallId;
use dolphin_ui::entities::{LibraryEntity, NavigationEntity};
use dolphin_ui::home_stage::InstallContextMenu;
use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, QuitMode,
    Render, Styled, Window, WindowBounds, WindowOptions, div, size,
};

#[test]
fn install_context_menu_popup_scope_traps_navigation_and_restores_focus_on_back() {
    struct Host {
        menu: Entity<InstallContextMenu>,
        nav: Entity<NavigationEntity>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let s = DesignTokens::default().scale;
            let mut root = div().child(FocusScope::new(
                "base_scope",
                ScopeLayer::Base,
                FocusNode::new(
                    "sidebar_game_0",
                    FocusRole::Action,
                    div().w(s.pixels(48.0)).h(s.pixels(48.0)),
                ),
            ));
            if self.nav.read(cx).context_menu_open {
                root = root.child(self.menu.clone());
            }
            root
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let (window, nav, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let nav = cx.new(|_| NavigationEntity::default());
                    let lib = cx.new(|_| LibraryEntity::default());
                    let backend: Arc<dyn LauncherBackend> = Arc::new(common::StubBackend::new());
                    let menu = cx.new(|cx| {
                        InstallContextMenu::new(
                            Some(InstallId::from("genshin")),
                            DesignTokens::default().scale.pixels(120.0),
                            backend,
                            nav.clone(),
                            lib,
                            cx,
                        )
                    });
                    nav.update(cx, |n, cx| {
                        n.set_context_menu(true);
                        cx.notify();
                    });
                    let s = DesignTokens::default().scale;
                    let nav_host = nav.clone();
                    let window: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(800.0), s.pixels(600.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|_| Host {
                                    menu,
                                    nav: nav_host,
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    (window, nav, events)
                });

                cx.update(|cx| {
                    assert_eq!(
                        cx.global::<FocusEngine>().top_scope_layer(),
                        Some(ScopeLayer::Popup)
                    );
                    window
                        .update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("nav and back");
                });

                cx.update(|cx| {
                    assert!(!nav.read(cx).context_menu_open);
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("base_scope")),
                        Some(&FocusNodeId::from("sidebar_game_0"))
                    );
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()),
                        vec![ComponentSfxEvent::Focus, ComponentSfxEvent::Back]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}
