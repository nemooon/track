//! Icons beyond gpui-component's built-in set, served next to its assets.
use gpui::{AssetSource, SharedString};

gpui_kit_assets::icon_assets!(ExtraIcons, [Pipette, Archive, ArchiveRestore, Trash, CalendarCog, ClipboardList, Bell, EllipsisVertical, Github, Pin]);

// In the browser gpui-component would download each of its icons the first time it is drawn; the
// demo carries the ones the app and the components name instead.
#[cfg(target_family = "wasm")]
gpui_kit_assets::icon_assets!(ComponentIcons, [ArrowDown, ArrowUp, Asterisk, Ban, BookOpen, Bot, Calendar, CaseSensitive, Check, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, ChevronsUpDown, CircleCheck, CircleX, Close, Copy, Delete, Ellipsis, ExternalLink, Eye, EyeOff, File, FileText, Folder, HardDrive, Inbox, Info, Inspector, Loader, LoaderCircle, Maximize, Mic, Minimize, Minus, PanelBottom, PanelBottomOpen, PanelLeft, PanelLeftClose, PanelLeftOpen, PanelRight, PanelRightClose, PanelRightOpen, Plus, RefreshCw, Replace, Search, SortAscending, SortDescending, Square, Star, StarFill, TriangleAlert, Undo2, User, WindowClose, WindowMaximize, WindowMinimize, WindowRestore]);

/// gpui-component's assets plus the extra Lucide icons this app uses.
pub struct AppAssets(pub gpui_kit_assets::Assets);

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        #[cfg(target_family = "wasm")]
        if let Some(bytes) = ComponentIcons.load(path)? {
            return Ok(Some(bytes));
        }
        self.0.load(path)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut paths = self.0.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// The eyedropper (Lucide `pipette`).
pub fn pipette() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::Pipette.path())
}

/// Archive (Lucide `archive`).
pub fn archive() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::Archive.path())
}

/// Restore from the archive (Lucide `archive-restore`).
pub fn archive_restore() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::ArchiveRestore.path())
}

/// Delete (Lucide `trash`).
pub fn trash() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::Trash.path())
}

/// The day menu: 休暇・予定 (Lucide `calendar-cog`).
pub fn calendar_cog() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::CalendarCog.path())
}

/// The header's app menu (Lucide `ellipsis-vertical`).
pub fn ellipsis_vertical() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::EllipsisVertical.path())
}

/// The repository link in 「Track について」 (Lucide `github`).
pub fn github() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::Github.path())
}

/// A tag that comes with the project (Lucide `pin`).
pub fn pin() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::Pin.path())
}

/// The notice history in the status bar (Lucide `bell`).
pub fn bell() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::Bell.path())
}

/// The reports page (Lucide `clipboard-list`): a list of totals, not a chart.
pub fn clipboard_list() -> gpui_component::Icon {
    gpui_component::Icon::empty().path(gpui_kit_assets::IconName::ClipboardList.path())
}
