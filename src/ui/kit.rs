//! Small pieces the whole window is built from.

use std::rc::Rc;

use gpui::accesskit::{Role, Toggled};
use gpui::{
    AnyView, App, BoxShadow, Context, ElementId, FontFeatures, Global, Hsla, IntoElement, Render,
    SharedString, Stateful, StyledText, Svg, Window, div, point, prelude::*, px, svg,
};

use crate::icons::Icon;
use crate::theme::{Theme, ThemeId};

pub const UI_FONT: &str = "Inter";
pub const CODE_FONT: &str = "JetBrains Mono";
/// Code at its usual size, and the height of a line of it.
pub const CODE_SIZE: f32 = 13.5;
pub const CODE_LINE: f32 = 22.;

/// The theme and the size of code in use. Every part of the window reads them from here.
pub struct Look {
    pub theme: ThemeId,
    pub text: f32,
}

impl Global for Look {}

pub fn theme(cx: &App) -> &'static Theme {
    cx.global::<Look>().theme.theme()
}

/// How much larger than usual the user wants to read code.
pub fn zoom(cx: &App) -> f32 {
    cx.global::<Look>().text / CODE_SIZE
}

/// The code font without ligatures: `!=` keeps two letters, as it is in the file.
pub fn code_font() -> gpui::Font {
    gpui::Font { features: FontFeatures::disable_ligatures(), ..gpui::font(CODE_FONT) }
}

pub fn icon(icon: Icon) -> Svg {
    let (width, height) = icon.size();
    svg().path(icon.path()).w(px(width)).h(px(height)).flex_none()
}

/// Anything that can be pressed with the mouse or the keyboard.
pub fn tap(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .items_center()
        .focus_visible(move |style| style.shadow(vec![ring(t.accent, 2.)]))
}

/// A button with a border, the usual one in toolbars.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    let label = label.into();
    tap(id, label.clone(), t)
        .h(px(32.))
        .px(px(11.))
        .flex_none()
        .justify_center()
        .border_1()
        .border_color(t.border)
        .rounded(px(6.))
        .bg(t.panel)
        .hover(|style| style.bg(t.sel))
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(label)
}

/// The one button a panel or a message is about, while it cannot be used yet.
pub fn not_yet(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    let label = label.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(14.))
        .flex_none()
        .rounded(px(6.))
        .bg(t.sel)
        .text_color(t.muted)
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(label)
}

/// The one button a panel or a message is about.
pub fn primary(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    let label = label.into();
    tap(id, label.clone(), t)
        .h(px(32.))
        .px(px(14.))
        .flex_none()
        .justify_center()
        .rounded(px(6.))
        .bg(t.accent)
        .hover(|style| style.opacity(0.9))
        .text_color(t.on_accent)
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(label)
}

/// A button that looks like a link.
pub fn link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    let label = label.into();
    tap(id, label.clone(), t)
        .h(px(26.))
        .px(px(8.))
        .flex_none()
        .rounded(px(5.))
        .text_size(px(12.))
        .underline()
        .hover(|style| style.bg(t.sel))
        .whitespace_nowrap()
        .child(label)
}

/// A square button with only an icon.
pub fn icon_button(
    id: impl Into<ElementId>,
    shape: Icon,
    size: f32,
    label: impl Into<SharedString>,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    let label = label.into();
    tap(id, label.clone(), t)
        .size(px(size))
        .flex_none()
        .justify_center()
        .rounded(px(6.))
        .text_color(t.muted)
        .hover(|style| style.bg(t.sel))
        .tooltip(tip(label))
        .child(icon(shape).text_color(t.muted))
}

pub type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// A name, whether it is the chosen one, what it does, and what to say about it.
pub type Segment = (SharedString, bool, Press, Option<String>);

/// Buttons side by side of which one is chosen.
pub fn segments(
    id: &'static str,
    height: f32,
    wide: bool,
    options: impl IntoIterator<Item = Segment>,
    t: &'static Theme,
) -> impl IntoElement {
    let options = options.into_iter().enumerate().map(|(index, (label, on, press, about))| {
        tap((id, index), label.clone(), t)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .h(px(height))
            .px(px(12.))
            .when(wide, |it| it.flex_1())
            .justify_center()
            .rounded(px(6.))
            .text_size(px(12.))
            .whitespace_nowrap()
            .text_color(if on { t.strong } else { t.muted })
            .when(on, |it| it.bg(t.sel))
            .when(!on, |it| it.hover(|style| style.text_color(t.strong)))
            .on_click(move |_, window, cx| press(window, cx))
            .when_some(about, |it, about| it.tooltip(tip(about)))
            .child(label)
    });
    div()
        .flex()
        .flex_none()
        .p(px(2.))
        .gap(px(2.))
        .bg(t.bg)
        .border_1()
        .border_color(t.border)
        .rounded(px(8.))
        .children(options)
}

pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    box_to_tick(id.into(), label.into(), on, t)
        .border_color(if on { t.accent } else { t.muted })
        .when(on, |it| it.bg(t.accent).child(icon(Icon::Check).text_color(t.on_accent)))
}

/// A checkbox for lists where most rows end up ticked: only the tick stays, without the box.
pub fn quiet_checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    box_to_tick(id.into(), label.into(), on, t)
        .border_color(if on { gpui::Rgba::default() } else { t.muted })
        .when(on, |it| it.child(icon(Icon::Check).text_color(t.added)))
}

fn box_to_tick(id: ElementId, label: SharedString, on: bool, t: &'static Theme) -> Stateful<gpui::Div> {
    tap(id, label, t)
        .role(Role::CheckBox)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .size(px(16.))
        .flex_none()
        .justify_center()
        .rounded(px(4.))
        .border_1()
}

/// A field that opens a list of choices.
pub fn select(
    id: impl Into<ElementId>,
    label: &'static str,
    value: impl Into<SharedString>,
    t: &'static Theme,
) -> Stateful<gpui::Div> {
    tap(id, label, t)
        .role(Role::ComboBox)
        .h(px(32.))
        .px(px(8.))
        .gap(px(8.))
        .justify_between()
        .border_1()
        .border_color(t.border)
        .rounded(px(6.))
        .bg(t.bg)
        .text_color(t.text)
        .text_size(px(13.))
        .child(line(value))
        .child(icon(Icon::Down).text_color(t.muted))
}

pub fn dot(size: f32, color: impl Into<Hsla>) -> gpui::Div {
    div().size(px(size)).flex_none().rounded(px(size / 2.)).bg(color.into())
}

pub fn note(text: impl Into<SharedString>, t: &'static Theme) -> gpui::Div {
    div().m(px(8.)).text_size(px(13.)).line_height(px(19.5)).text_color(t.muted).child(text.into())
}

pub fn heading(text: impl Into<SharedString>, t: &'static Theme) -> gpui::Div {
    div().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.muted).child(text.into())
}

/// One line that ends in `…` when it does not fit.
pub fn line(text: impl Into<SharedString>) -> gpui::Div {
    div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(StyledText::new(text))
}

pub fn ring(color: impl Into<Hsla>, width: f32) -> BoxShadow {
    BoxShadow {
        color: color.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(width),
        inset: false,
    }
}

pub fn shadow(y: f32, blur: f32, alpha: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: gpui::black().opacity(alpha),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }]
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .max_w(px(360.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.border)
            .bg(t.raised)
            .text_color(t.text)
            .text_size(px(12.))
            .font_family(UI_FONT)
            .shadow(shadow(4., 12., 0.25))
            .child(self.0.clone())
    }
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}
