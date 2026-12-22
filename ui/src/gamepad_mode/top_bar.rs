use gpui::{
    Animation, AnimationExt, AnyElement, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    Styled, StyledImage, div, ease_out_quint, img,
};
use dolphin_components::tokens::DesignTokens;
use dolphin_ui_controllers::gamepad_ui::CardMorphPhase;

pub use crate::global_hud::top_bar::{
    app_update_badge_count, format_clock_12h, hud_update_badge_count, proton_update_badge_count,
    total_settings_update_badge_count,
};

/// Renders the Gamepad Mode top-left brand logo on Home, with smooth fade-and-scale
/// during Detail card morph transitions.
pub fn render_brand_logo(
    show_brand_logo: bool,
    morph_phase: CardMorphPhase,
    morph_gen: usize,
    t: &DesignTokens,
) -> AnyElement {
    let base_logo_w = f32::from(t.scale.home_brand_logo_width());
    let base_logo_h = f32::from(t.scale.home_brand_logo_height());

    let brand_logo_el: Option<AnyElement> = if !show_brand_logo {
        None
    } else {
        match morph_phase {
            CardMorphPhase::Closed => Some(
                img("logo/logo-horizontal.png")
                    .w(t.scale.home_brand_logo_width())
                    .h(t.scale.home_brand_logo_height())
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
            ),
            CardMorphPhase::Open => None,
            CardMorphPhase::Expanding | CardMorphPhase::Collapsing => {
                let is_collapsing = morph_phase == CardMorphPhase::Collapsing;
                Some(
                    div()
                        .id("gamepad-top-brand-logo-anim-wrap")
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .with_animation(
                            ("gamepad-top-brand-logo", morph_gen),
                            Animation::new(t.motion.card_morph()).with_easing(ease_out_quint()),
                            move |this, delta| {
                                let p = (if is_collapsing { 1.0 - delta } else { delta })
                                    .clamp(0.0, 1.0);
                                let scale = 1.0 + 0.06 * p;
                                this.child(
                                    div()
                                        .opacity((1.0 - p).clamp(0.0, 1.0))
                                        .child(
                                            img("logo/logo-horizontal.png")
                                                .w(gpui::Pixels::from(base_logo_w * scale))
                                                .h(gpui::Pixels::from(base_logo_h * scale))
                                                .object_fit(ObjectFit::Contain),
                                        ),
                                )
                            },
                        )
                        .into_any_element(),
                )
            }
        }
    };

    div()
        .id("gamepad-top-brand-logo")
        .px(t.scale.space_xl())
        .pt(t.scale.space_md())
        .flex()
        .items_center()
        .flex_shrink_0()
        .children(brand_logo_el)
        .into_any_element()
}
