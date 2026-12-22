//! The icons of the interface, drawn in one colour that the text colour decides.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Add,
    Search,
    Follow,
    Bell,
    Settings,
    Group,
    More,
    Folder,
    Hide,
    Close,
    Opened,
    Closed,
    Up,
    Down,
    Right,
    Check,
    Usage,
    Minimize,
    Maximize,
    CloseWindow,
    Project,
    Changes,
    Git,
    Structure,
    Bookmarks,
    Pulls,
    Problems,
    Terminal,
}

impl Icon {
    pub const ALL: &[Icon] = &[
        Icon::Add,
        Icon::Search,
        Icon::Follow,
        Icon::Bell,
        Icon::Settings,
        Icon::Group,
        Icon::More,
        Icon::Folder,
        Icon::Hide,
        Icon::Close,
        Icon::Opened,
        Icon::Closed,
        Icon::Up,
        Icon::Down,
        Icon::Right,
        Icon::Check,
        Icon::Usage,
        Icon::Minimize,
        Icon::Maximize,
        Icon::CloseWindow,
        Icon::Project,
        Icon::Changes,
        Icon::Git,
        Icon::Structure,
        Icon::Bookmarks,
        Icon::Pulls,
        Icon::Problems,
        Icon::Terminal,
    ];

    pub fn path(self) -> SharedString {
        format!("{self:?}.svg").into()
    }

    /// Width and height in the design.
    pub fn size(self) -> (f32, f32) {
        let ((width, height), ..) = self.parts();
        (width, height)
    }

    /// Size, stroke width (`None` for a filled shape) and shapes.
    #[rustfmt::skip]
    fn parts(self) -> ((f32, f32), Option<f32>, &'static str) {
        match self {
            Icon::Add => ((14., 14.), Some(1.6), r#"<path d="M7 2v10M2 7h10"/>"#),
            Icon::Search => ((16., 16.), Some(1.5), r#"<circle cx="7" cy="7" r="4.5"/><path d="M10.5 10.5 14 14"/>"#),
            Icon::Follow => ((16., 16.), Some(1.5), r#"<circle cx="8" cy="8" r="5.5"/><circle cx="8" cy="8" r="1.6"/>"#),
            Icon::Bell => ((16., 16.), Some(1.5), r#"<path d="M3.5 11.5h9l-1.2-1.8V7a3.3 3.3 0 0 0-6.6 0v2.7zM6.6 13.6h2.8"/>"#),
            Icon::Settings => ((18., 18.), Some(1.5), r#"<path d="M2 5h7M13 5h3M2 13h3M9 13h7"/><circle cx="11" cy="5" r="2"/><circle cx="7" cy="13" r="2"/>"#),
            Icon::Group => ((16., 16.), Some(1.4), r#"<rect x="2" y="5" width="12" height="9" rx="2"/><path d="M4 3h8"/>"#),
            Icon::More => ((16., 16.), None, r#"<circle cx="3" cy="8" r="1.4"/><circle cx="8" cy="8" r="1.4"/><circle cx="13" cy="8" r="1.4"/>"#),
            Icon::Folder => ((16., 14.), Some(1.3), r#"<path stroke-linejoin="round" d="M1.5 2h4.2l1.6 1.8h7.2v8.4h-13z"/>"#),
            Icon::Hide => ((12., 12.), Some(1.6), r#"<path d="M2 6h8"/>"#),
            Icon::Close => ((12., 12.), Some(1.4), r#"<path d="M2.5 2.5l7 7M9.5 2.5l-7 7"/>"#),
            Icon::Opened => ((10., 10.), None, r#"<path d="M2 3.2h6L5 7.6z"/>"#),
            Icon::Closed => ((10., 10.), None, r#"<path d="M3.2 2v6l4.4-3z"/>"#),
            Icon::Up => ((12., 12.), Some(1.6), r#"<path d="M2.5 7.5 6 4l3.5 3.5"/>"#),
            Icon::Down => ((12., 12.), Some(1.6), r#"<path d="M2.5 4.5 6 8l3.5-3.5"/>"#),
            Icon::Right => ((12., 12.), Some(1.6), r#"<path d="M4.5 2.5 8 6 4.5 9.5"/>"#),
            Icon::Check => ((12., 12.), Some(1.8), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M2.5 6.3 5 8.8l4.5-5.3"/>"#),
            Icon::Usage => ((13., 12.), None, r#"<rect x="0" y="6" width="3" height="6" rx="1"/><rect x="5" y="2" width="3" height="10" rx="1"/><rect x="10" y="4" width="3" height="8" rx="1"/>"#),
            Icon::Minimize => ((10., 10.), Some(1.3), r#"<path d="M2 7h6"/>"#),
            Icon::Maximize => ((10., 10.), Some(1.3), r#"<path d="M2 2h6v6H2z"/>"#),
            Icon::CloseWindow => ((10., 10.), Some(1.3), r#"<path d="M2 2l6 6M8 2 2 8"/>"#),
            Icon::Project => ((20., 20.), Some(1.5), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M2.5 5h5l2 2.2h8V16h-15z"/>"#),
            Icon::Changes => ((20., 20.), Some(1.5), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M3 5h9M3 10h5M3 15h5M11 13.5l2.5 2.5 4.5-5.5"/>"#),
            Icon::Git => ((20., 20.), Some(1.5), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M4.2 4.5a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0M4.2 15.5a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0M12.2 6.5a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0M6 6.3v7.4M14 8.3c0 3-3.5 3-8 4"/>"#),
            Icon::Structure => ((20., 20.), Some(1.5), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M3.5 3.5h5v4h-5zM11.5 12.5h5v4h-5zM6 7.5v7h5.5"/>"#),
            Icon::Bookmarks => ((20., 20.), Some(1.5), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M5.5 3h9v14L10 13.5 5.5 17z"/>"#),
            Icon::Pulls => ((20., 20.), Some(1.5), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M3.2 5a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0M3.2 15a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0M13.2 15a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0M5 6.8v6.4M15 13.2V8c0-2-1-3-3-3h-2M12 2.8 9.8 5 12 7.2"/>"#),
            Icon::Problems => ((20., 20.), Some(1.5), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M10 3.5 17.5 16.5h-15zM10 8.5v4M10 14.4v.1"/>"#),
            Icon::Terminal => ((20., 20.), Some(1.5), r#"<path stroke-linejoin="round" stroke-linecap="round" d="M2.5 4h15v12h-15zM5.5 8l2.5 2-2.5 2M10.5 12.5H14"/>"#),
        }
    }

    fn svg(self) -> String {
        let ((width, height), stroke, shapes) = self.parts();
        let look = match stroke {
            Some(width) => format!(r#"fill="none" stroke="black" stroke-width="{width}""#),
            None => r#"fill="black""#.into(),
        };
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" {look}>{shapes}</svg>"#
        )
    }
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let icon = Icon::ALL.iter().find(|icon| icon.path() == path);
        Ok(icon.map(|icon| Cow::Owned(icon.svg().into_bytes())))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Icon::ALL.iter().map(|icon| icon.path()).collect())
    }
}
