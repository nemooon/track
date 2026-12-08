//! 「アップデートを確認…」: a window of its own that checks GitHub for a newer release, shows its
//! release notes, and updates by replacing Track.app with the release's zip (macOS) or through the
//! release's installer (Windows), then offers a restart.
use crate::ui::theme::*;
use gpui::{
    AnyWindowHandle, App, AppContext, Context, Global, InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window, WindowBounds, WindowOptions, div, prelude::FluentBuilder, px, size,
};
use gpui_component::Root;
use gpui_component::text::TextView;
use std::sync::Arc;
use track_core::self_update::Blocked;
use track_core::update::{Release, is_newer};

/// Where the newest release comes from and how Track is updated (GitHub, and the release's zip on
/// macOS or its installer on Windows; tests swap in stand-ins). Fetch and install run off the
/// main thread.
/// Reads the newest release.
pub type Fetch = Arc<dyn Fn() -> Result<Release, String> + Send + Sync>;
/// Downloads and prepares a release (macOS: the new Track.app beside the old one, not yet in
/// place), or gets its installer ready (Windows).
pub type Install = Arc<dyn Fn(&Release) -> Result<(), String> + Send + Sync>;
/// 「再起動」 after the update: what to do before Track goes (macOS: put the prepared Track.app
/// in place), and whether it restarts itself (macOS) or quits for the installer, which opens it
/// again (Windows).
pub type Finish = Arc<dyn Fn(&Release) -> Result<AfterUpdate, String> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterUpdate {
    Restart,
    Quit,
}

#[derive(Clone)]
pub struct UpdateSource {
    pub fetch: Fetch,
    pub install: Install,
    pub finish: Finish,
    /// Whether Track can update itself: it can replace its own Track.app (macOS) or was put in
    /// place by the installer (Windows). If not, it shows how to download the new version instead.
    pub self_update: bool,
    /// Why Track cannot replace its own Track.app (macOS), to pick the first line of the manual
    /// steps. `None` on Windows and in the sample.
    pub blocked: Option<Blocked>,
}

impl Global for UpdateSource {}

/// What the update window says while updating and once done, per platform.
struct Texts {
    updating: &'static str,
    done_heading: &'static str,
    done: &'static str,
}

const TEXTS: Texts = if cfg!(target_os = "macos") {
    Texts {
        updating: "ダウンロードしている間も、Track はそのまま使えます。",
        done_heading: "の準備ができました",
        done: "「再起動」で新しいバージョンに入れ替えて開き直します。記録と設定はそのまま引き継がれます。",
    }
} else {
    Texts {
        updating: "インストーラーをダウンロードしている間も、Track はそのまま使えます。",
        done_heading: "の準備ができました",
        done: "「再起動」で Track を一度終了し、インストーラーが入れ替えてから開き直します。記録と設定はそのまま引き継がれます。",
    }
};

impl UpdateSource {
    /// GitHub's latest release, then its zip put in place of Track.app (macOS) or the release's
    /// installer (Windows). A development build never replaces the installed app (the dev guard).
    fn real() -> Self {
        let dev = || if track_core::guard::GUARDED { Err("開発版ではアップデートしません。".to_string()) } else { Ok(()) };
        if !cfg!(target_os = "macos") {
            return UpdateSource {
                fetch: Arc::new(track_core::update::fetch_latest),
                install: Arc::new(move |release: &Release| {
                    dev()?;
                    track_core::update::download_installer(&release.version).map(drop)
                }),
                finish: Arc::new(move |release: &Release| {
                    dev()?;
                    track_core::update::start_installer(&track_core::update::installer_download_path(&release.version))?;
                    Ok(AfterUpdate::Quit)
                }),
                self_update: std::env::current_exe().is_ok_and(|exe| track_core::update::installed_by_installer(&exe)),
                blocked: None,
            };
        }
        let blocked = track_core::self_update::blocked(track_core::update::current_app_bundle().as_deref());
        UpdateSource {
            fetch: Arc::new(track_core::update::fetch_latest),
            // Downloads and verifies the new Track.app beside the old one; nothing is replaced yet.
            install: Arc::new(move |release: &Release| {
                dev()?;
                let app = track_core::update::current_app_bundle().ok_or("Track.appのインストール先を確認できません。")?;
                track_core::self_update::download_and_prepare(release, &app)
            }),
            // Only now is Track.app replaced (two renames).
            finish: Arc::new(move |_| {
                dev()?;
                let app = track_core::update::current_app_bundle().ok_or("Track.appのインストール先を確認できません。")?;
                track_core::self_update::swap(&app)?;
                Ok(AfterUpdate::Restart)
            }),
            self_update: blocked.is_none(),
            blocked,
        }
    }
}

/// Swaps in a stand-in for GitHub (tests).
#[cfg(test)]
pub fn set_source(source: UpdateSource, cx: &mut App) {
    cx.set_global(source);
}

/// A sample newer release whose update pretends to succeed (after a moment), to look at the
/// window without a real release. Used by development builds started with
/// `TRACK_GPUI_UPDATE_PREVIEW=<version>` (with `TRACK_GPUI_UPDATE_DOWNLOAD=1`, as if installed
/// from the zip or DMG). 「再起動」 just restarts the development build.
pub fn preview_source(version: &str, self_update: bool) -> UpdateSource {
    let version = version.to_string();
    UpdateSource {
        fetch: Arc::new(move || {
            Ok(Release {
                version: version.clone(),
                notes: "## 新しくなったこと\n\n- これは確認用の見本のリリースノートです\n- **太字**や`コード`、[リンク](https://github.com/nemooon/track)も表示できます\n\n## 直したこと\n\n- 実際のリリースでは、GitHub に書いた内容がここに出ます".into(),
                url: "https://github.com/nemooon/track/releases".into(),
                ..Default::default()
            })
        }),
        install: Arc::new(|_| {
            std::thread::sleep(std::time::Duration::from_secs(2));
            Ok(())
        }),
        finish: Arc::new(|_| Ok(AfterUpdate::Restart)),
        self_update,
        blocked: None,
    }
}

fn source(cx: &App) -> UpdateSource {
    if let Some(s) = cx.try_global::<UpdateSource>() {
        return s.clone();
    }
    // Development builds only: the preview never reaches a packaged app.
    match std::env::var("TRACK_GPUI_UPDATE_PREVIEW") {
        Ok(v) if track_core::guard::GUARDED && !cfg!(test) && !v.is_empty() => preview_source(&v, std::env::var("TRACK_GPUI_UPDATE_DOWNLOAD").as_deref() != Ok("1")),
        _ => UpdateSource::real(),
    }
}

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

enum Stage {
    Checking,
    Current,
    Available(Release),
    Updating(Release),
    Updated(Release),
    /// The reason, and the release when the check itself worked (so the update can be retried).
    Failed(String, Option<Release>),
}

pub struct UpdateWindow {
    stage: Stage,
    /// Track can update itself (read once when the window opens; see `UpdateSource::self_update`).
    self_update: bool,
    /// Why it cannot (read with `self_update`; see `UpdateSource::blocked`).
    blocked: Option<Blocked>,
}

struct OpenUpdate {
    window: AnyWindowHandle,
    view: WeakEntity<UpdateWindow>,
}

impl Global for OpenUpdate {}

pub fn update_window(cx: &App) -> Option<(AnyWindowHandle, gpui::Entity<UpdateWindow>)> {
    let open = cx.try_global::<OpenUpdate>()?;
    let view = open.view.upgrade()?;
    cx.windows().contains(&open.window).then_some((open.window, view))
}

/// Opens the update window, or brings the open one forward and checks again, except while an
/// update is running or ready to restart (checking would offer 「アップデート」 again).
pub fn open_update(cx: &mut App) {
    if let Some((window, view)) = update_window(cx) {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        view.update(cx, |v, cx| {
            if !matches!(v.stage, Stage::Updating(_) | Stage::Updated(_)) {
                v.check(cx);
            }
        });
        return;
    }
    let bounds = gpui::Bounds::centered(None, size(px(480.), px(420.)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(crate::ui::caption::secondary_titlebar("アップデート")),
            is_minimizable: false,
            ..Default::default()
        },
        |window, cx| {
            let view = cx.new(|cx| {
                let source = source(cx);
                let mut v = UpdateWindow { stage: Stage::Checking, self_update: source.self_update, blocked: source.blocked };
                v.check(cx);
                v
            });
            cx.set_global(OpenUpdate { window: window.window_handle(), view: view.downgrade() });
            cx.new(|cx| Root::new(view, window, cx))
        },
    );
    if let Ok(handle) = opened {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
    }
}

impl UpdateWindow {
    fn check(&mut self, cx: &mut Context<Self>) {
        self.stage = Stage::Checking;
        let fetch = source(cx).fetch;
        let task = cx.background_executor().spawn(async move { fetch() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                // A late answer must not replace what happened since (an update started).
                if !matches!(this.stage, Stage::Checking) {
                    return;
                }
                this.stage = match result {
                    Ok(r) if is_newer(&r.version, CURRENT_VERSION) => Stage::Available(r),
                    Ok(_) => Stage::Current,
                    Err(e) => Stage::Failed(e, None),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 「再起動」: restarts (macOS) or starts the installer and quits so it can replace Track
    /// (Windows; the installer opens it again).
    fn finish(&mut self, release: Release, cx: &mut Context<Self>) {
        match (source(cx).finish)(&release) {
            Ok(AfterUpdate::Restart) => cx.restart(),
            Ok(AfterUpdate::Quit) => cx.quit(),
            Err(e) => {
                self.stage = Stage::Failed(e, Some(release));
                cx.notify();
            }
        }
    }

    /// 「アップデート」: one at a time (`self_update` also refuses a second preparation).
    fn install(&mut self, release: Release, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Updating(_)) {
            return;
        }
        self.stage = Stage::Updating(release.clone());
        let install = source(cx).install;
        let r = release.clone();
        // A thread of its own: a download can take minutes and must not hold a shared worker.
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(install(&r));
        });
        cx.spawn(async move |this, cx| {
            let result = rx.recv().await.unwrap_or_else(|_| Err("アップデートが途中で止まりました。".to_string()));
            let _ = this.update(cx, |this, cx| {
                if !matches!(this.stage, Stage::Updating(_)) {
                    return;
                }
                this.stage = match result {
                    Ok(()) => Stage::Updated(release),
                    Err(e) => Stage::Failed(e, Some(release)),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn button(id: &'static str, label: &'static str, primary: bool, p: Palette) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .px_3()
        .py_1()
        .rounded_md()
        .text_size(px(13.))
        .cursor_pointer()
        .map(|d| if primary { d.bg(p.primary).text_color(p.on_color).hover(move |s| s.bg(p.primary_hover)) } else { d.border_1().border_color(p.border).text_color(p.text).hover(move |s| s.bg(p.hover)) })
        .child(label)
}

/// The same button, greyed out and not pressable (while updating).
fn disabled_button(id: &'static str, label: &'static str, primary: bool, p: Palette) -> gpui::Div {
    div()
        .debug_selector(move || id.into())
        .px_3()
        .py_1()
        .rounded_md()
        .text_size(px(13.))
        .opacity(0.5)
        .map(|d| if primary { d.bg(p.primary).text_color(p.on_color) } else { d.border_1().border_color(p.border).text_color(p.text) })
        .child(label)
}

/// For a Track that cannot replace itself: how to update by hand (the first line says why, on
/// macOS), and the command that clears the quarantine flag on the new copy (with a button to
/// copy it).
fn download_help(blocked: Option<Blocked>, p: Palette) -> gpui::Div {
    let line = |t: &'static str| div().text_size(px(12.)).text_color(p.text_muted).child(t);
    // Windows: the installer replaces the app in place; the data folder stays as it is.
    if !cfg!(target_os = "macos") {
        return div()
            .debug_selector(|| "update-download-help".into())
            .flex()
            .flex_col()
            .gap_1()
            .child(line("zip から入れた Track は、ここからはアップデートできません。リリースのページから新しい zip をダウンロードして入れ替えるか、インストーラー（Track-<版>-setup.exe）で入れてください（以後はここからアップデートできます）。"))
            .child(line("データ（%APPDATA%\\Track）と設定はそのまま引き継がれます。"));
    }
    div()
        .debug_selector(|| "update-download-help".into())
        .flex()
        .flex_col()
        .gap_1()
        .child(match blocked {
            Some(Blocked::RunFromElsewhere) => line("Track をアプリケーションフォルダに移してから開き直すと、ここからアップデートできます。今すぐ入れ替えるには、リリースのページから DMG をダウンロードしてください。").debug_selector(|| "update-help-move".into()),
            Some(Blocked::NotWritable) => line("Track.app のあるフォルダに書き込めないため、ここからはアップデートできません。リリースのページから DMG をダウンロードし、Track.app を入れ替えてください。"),
            Some(Blocked::NotAnApp) | None => line("ここからはアップデートできません。リリースのページから DMG をダウンロードし、Track.app を入れ替えてください。"),
        })
        .child(line("入れ替えたら、開く前にターミナルで次を実行して隔離属性を外してください。"))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().px_2().py_1().rounded_md().bg(p.surface).border_1().border_color(p.border).font_family(crate::ui::theme::MONO).text_size(px(11.)).text_color(p.text).child(track_core::update::QUARANTINE_COMMAND))
                .child(button("update-quarantine-copy", "コピー", false, p).on_click(|_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(track_core::update::QUARANTINE_COMMAND.into())))),
        )
}

impl Render for UpdateWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let heading = |t: String| div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(p.text).child(t);
        let muted = |t: String| div().text_size(px(12.)).text_color(p.text_muted).child(t);
        let notes = |r: &Release| {
            div()
                .id("update-notes-scroll")
                .debug_selector(|| "update-notes".into())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .text_size(px(13.))
                .child(if r.notes.is_empty() { div().text_color(p.text_muted).child("リリースノートはありません").into_any_element() } else { TextView::markdown(SharedString::from(format!("notes-{}", r.version)), r.notes.clone()).into_any_element() })
        };
        let close = button("update-close", "閉じる", false, p).on_click(|_, window, _| window.remove_window());
        let body = div().size_full().flex().flex_col().gap_3().px_5().pt(px(if crate::ui::caption::SHOWN { 20. } else { 44. })).pb_4().bg(p.bg).text_color(p.text);
        let _ = window;
        match &self.stage {
            Stage::Checking => body.child(heading("アップデートを確認しています…".into())),
            Stage::Current => body
                .child(div().debug_selector(|| "update-current".into()).child(heading(format!("Track {CURRENT_VERSION} は最新版です"))))
                .child(div().flex_1())
                .child(div().flex().justify_end().child(close)),
            Stage::Available(r) if !self.self_update => {
                let url = r.url.clone();
                body.child(heading(format!("新しいバージョン {} があります", r.version)))
                    .child(muted(format!("今のバージョン: {CURRENT_VERSION}")))
                    .child(notes(r))
                    .child(download_help(self.blocked, p))
                    .child(
                        div().flex().justify_end().gap_2().child(button("update-later", "あとで", false, p).on_click(|_, window, _| window.remove_window())).child(
                            button("update-download", "ダウンロードページを開く", true, p).on_click(move |_, _, cx| cx.open_url(&url)),
                        ),
                    )
            }
            Stage::Available(r) => {
                let r2 = r.clone();
                body.child(heading(format!("新しいバージョン {} があります", r.version)))
                    .child(muted(format!("今のバージョン: {CURRENT_VERSION}")))
                    .child(notes(r))
                    .child(
                        div().flex().justify_end().gap_2().child(button("update-later", "あとで", false, p).on_click(|_, window, _| window.remove_window())).child(
                            button("update-install", "アップデート", true, p).on_click(cx.listener(move |this, _, _, cx| this.install(r2.clone(), cx))),
                        ),
                    )
            }
            // The actions stay where they were, greyed out, so nothing jumps.
            Stage::Updating(r) => body
                .child(heading(format!("バージョン {} にアップデートしています…", r.version)))
                .child(muted(TEXTS.updating.into()))
                .child(notes(r))
                .child(div().flex().justify_end().gap_2().child(disabled_button("update-later", "あとで", false, p)).child(disabled_button("update-installing", "アップデート中…", true, p))),
            Stage::Updated(r) => {
                let r2 = r.clone();
                body.child(div().debug_selector(|| "update-done".into()).child(heading(format!("バージョン {} {}", r.version, TEXTS.done_heading))))
                    .child(muted(TEXTS.done.into()))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(button("update-later", "あとで", false, p).on_click(|_, window, _| window.remove_window()))
                            .child(button("update-restart", "再起動", true, p).on_click(cx.listener(move |this, _, _, cx| this.finish(r2.clone(), cx)))),
                    )
            }
            Stage::Failed(reason, release) => {
                let release = release.clone();
                body.child(heading(if release.is_some() { "アップデートできませんでした".into() } else { "アップデートを確認できませんでした".into() }))
                    .child(div().debug_selector(|| "update-error".into()).text_size(px(12.)).text_color(p.danger).child(reason.clone()))
                    .when_some(release.as_ref(), |d, r| d.child(notes(r)))
                    .when(release.is_none(), |d| d.child(div().flex_1()))
                    .child(div().flex().justify_end().gap_2().child(close).map(|d| match release {
                        // Retrying cannot fix every cause (no hash, Track.app cannot be moved), so
                        // the manual way stays open.
                        Some(r) => {
                            let url = r.url.clone();
                            d.child(button("update-download", "ダウンロードページを開く", true, p).on_click(move |_, _, cx| cx.open_url(&url)))
                                .child(button("update-install", "もう一度アップデート", true, p).on_click(cx.listener(move |this, _, _, cx| this.install(r.clone(), cx))))
                        }
                        None => d.child(button("update-retry", "もう一度確認", true, p).on_click(cx.listener(|this, _, _, cx| this.check(cx)))),
                    }))
            }
        }
    }
}
