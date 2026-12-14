//! 「AI」: the generation provider. Saved to gpui-config.json.
use super::form::{self, Actions};
use crate::app::AppState;
use crate::ui::theme::*;
use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Task,
    Window, div, prelude::FluentBuilder, px,
};
use gpui_component::IndexPath;
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::searchable_list::SearchableListItem;
use gpui_component::select::{Select, SelectEvent, SelectState};
use std::time::Duration;
use track_core::ai::models::{CodexModelCatalog, codex_models, default_codex_home};
use track_core::ai::{AiStatus, provider_from_config};
use track_core::config::{Config, ConfigPatch};
use track_core::model::SettingsPatch;

/// The guides saved in the DB (empty until the app's data has loaded).
fn saved_guides(state: &Entity<AppState>, cx: &gpui::App) -> (String, String) {
    state.read(cx).data.as_ref().map(|d| (d.settings.candidate_title_guide.clone(), d.settings.candidate_memo_guide.clone())).unwrap_or_default()
}

/// The choices, by key and label; Apple Intelligence only on macOS (`track_core::config::PROVIDERS`).
const PROVIDERS: [(&str, &str); 3] = [("apple-intelligence", "Apple Intelligence"), ("codex", "Codex"), ("custom-command", "カスタムコマンド")];

fn offered_providers() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    PROVIDERS.iter().filter(|(key, _)| track_core::config::PROVIDERS.contains(key))
}
/// models.ts: the catalog refreshes every 5 minutes while shown.
const MODELS_REFRESH: Duration = Duration::from_secs(5 * 60);

/// A model in the Codex model select (`""` = Codex's default model).
#[derive(Clone)]
pub struct ModelItem {
    id: String,
    label: SharedString,
}

impl SearchableListItem for ModelItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &String {
        &self.id
    }
}

pub struct AiSettings {
    state: Entity<AppState>,
    pub provider: String,
    /// The chosen Codex model (`""` = Codex's default).
    pub codex_model: String,
    /// The model select and the choices it was built with.
    pub model_select: Option<Entity<SelectState<Vec<ModelItem>>>>,
    model_choices: Vec<(String, String)>,
    pub codex_executable: Entity<InputState>,
    pub command_executable: Entity<InputState>,
    pub command_args: Entity<TextareaState>,
    /// 「AI との会話から候補を出す」
    pub candidates_enabled: bool,
    /// 「候補にタイトルとメモを付ける」
    pub candidate_naming: bool,
    /// 「名前付けに使う AI」 (`""` = 上の設定と同じ).
    pub naming_provider: String,
    /// 「タイトルの書き方」「メモの書き方」, saved to the DB's `Settings`.
    pub title_guide: Entity<TextareaState>,
    pub memo_guide: Entity<TextareaState>,
    /// The saved guides last put into the editors; an editor still showing them follows the DB.
    guides_shown: (String, String),
    saved: Config,
    pub status: Option<AiStatus>,
    pub models: Option<CodexModelCatalog>,
    models_loading: bool,
    saving: bool,
    save_error: Option<String>,
    _models_timer: Option<Task<()>>,
}

fn args_from_text(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

impl AiSettings {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = state.read(cx).api.full_config();
        let input = |v: &str, ph: &str, window: &mut Window, cx: &mut Context<Self>| {
            let e = cx.new(|cx| InputState::new(window, cx).placeholder(ph.to_string()).default_value(v.to_string()));
            cx.observe(&e, |_, _, cx| cx.notify()).detach();
            e
        };
        let codex_model = saved.ai_codex_model.clone();
        let codex_executable = input(&saved.ai_codex_executable, "自動検出", window, cx);
        let command_executable = input(&saved.ai_command_executable, "/path/to/command", window, cx);
        let command_args = cx.new(|cx| TextareaState::new(window, cx).rows(4).default_value(saved.ai_command_args.join("\n")));
        cx.observe(&command_args, |_, _, cx| cx.notify()).detach();
        let guides = saved_guides(&state, cx);
        let guide = |v: &str, window: &mut Window, cx: &mut Context<Self>| {
            let e = cx.new(|cx| TextareaState::new(window, cx).rows(3).default_value(v.to_string()));
            cx.observe(&e, |_, _, cx| cx.notify()).detach();
            e
        };
        let title_guide = guide(&guides.0, window, cx);
        let memo_guide = guide(&guides.1, window, cx);
        // Untouched editors follow the saved guides (they may load after the window opens).
        cx.observe_in(&state, window, |this: &mut Self, _, window, cx| {
            let saved = saved_guides(&this.state, cx);
            let (title, memo) = (this.title_guide.read(cx).value().to_string(), this.memo_guide.read(cx).value().to_string());
            if title == this.guides_shown.0 && saved.0 != this.guides_shown.0 {
                this.title_guide.update(cx, |t, cx| t.set_value(saved.0.clone(), window, cx));
                this.guides_shown.0 = saved.0;
            }
            if memo == this.guides_shown.1 && saved.1 != this.guides_shown.1 {
                this.memo_guide.update(cx, |t, cx| t.set_value(saved.1.clone(), window, cx));
                this.guides_shown.1 = saved.1;
            }
        })
        .detach();
        let mut s = AiSettings {
            state,
            provider: saved.ai_provider.clone(),
            codex_model,
            model_select: None,
            model_choices: vec![],
            codex_executable,
            command_executable,
            command_args,
            candidates_enabled: saved.candidates_enabled,
            candidate_naming: saved.candidate_naming,
            naming_provider: saved.candidate_naming_provider.clone(),
            title_guide,
            memo_guide,
            guides_shown: guides,
            saved,
            status: None,
            models: None,
            models_loading: false,
            saving: false,
            save_error: None,
            _models_timer: None,
        };
        s.refresh_status(cx);
        if s.provider == "codex" {
            s.start_models(cx);
        }
        s
    }

    fn draft(&self, cx: &gpui::App) -> ConfigPatch {
        ConfigPatch {
            // Nothing chosen yet (Windows starts this way): leave the provider out, so the rest of
            // the page still saves.
            ai_provider: (!self.provider.is_empty()).then(|| self.provider.clone()),
            ai_codex_model: Some(self.codex_model.trim().to_string()),
            ai_codex_executable: Some(self.codex_executable.read(cx).value().trim().to_string()),
            ai_command_executable: Some(self.command_executable.read(cx).value().trim().to_string()),
            ai_command_args: Some(args_from_text(&self.command_args.read(cx).value())),
            candidates_enabled: Some(self.candidates_enabled),
            candidate_naming: Some(self.candidate_naming),
            candidate_naming_provider: Some(self.naming_provider.clone()),
            ..Default::default()
        }
    }

    /// The guides as they would be saved (trimmed, like the DB does).
    fn guides(&self, cx: &gpui::App) -> (String, String) {
        (self.title_guide.read(cx).value().trim().to_string(), self.memo_guide.read(cx).value().trim().to_string())
    }

    fn config_dirty(&self, cx: &gpui::App) -> bool {
        let d = self.draft(cx);
        let s = &self.saved;
        d.ai_provider.as_deref().is_some_and(|p| p != s.ai_provider)
            || d.ai_codex_model.as_deref() != Some(s.ai_codex_model.as_str())
            || d.ai_codex_executable.as_deref() != Some(s.ai_codex_executable.as_str())
            || d.ai_command_executable.as_deref() != Some(s.ai_command_executable.as_str())
            || d.ai_command_args.as_ref() != Some(&s.ai_command_args)
            || d.candidates_enabled != Some(s.candidates_enabled)
            || d.candidate_naming != Some(s.candidate_naming)
            || d.candidate_naming_provider.as_deref() != Some(s.candidate_naming_provider.as_str())
    }

    /// While candidates are off the guides cannot be edited, and are neither checked nor saved.
    fn guides_dirty(&self, cx: &gpui::App) -> bool {
        self.candidates_enabled && self.guides(cx) != saved_guides(&self.state, cx)
    }

    fn dirty(&self, cx: &gpui::App) -> bool {
        self.config_dirty(cx) || self.guides_dirty(cx)
    }

    /// Checks before saving.
    pub fn validation(&self, cx: &gpui::App) -> Option<&'static str> {
        let d = self.draft(cx);
        // An empty memo guide is allowed: no memo is made then.
        let (title, _) = self.guides(cx);
        if self.provider == "custom-command" && d.ai_command_executable.as_deref().unwrap_or("").is_empty() {
            Some("実行するコマンドを指定してください")
        } else if d.ai_command_args.as_ref().is_some_and(|a| a.len() > 32) {
            Some("引数は32個以内で指定してください")
        } else if self.candidates_enabled && title.is_empty() {
            Some("タイトルの書き方を入力してください")
        } else {
            None
        }
    }

    /// The line under the naming AI: where the excerpts go, for the AI naming would use with the
    /// draft as it stands (「上の設定と同じ」 = the provider chosen above). None while neither is chosen.
    pub fn naming_note(&self) -> Option<&'static str> {
        let ai = if self.naming_provider.is_empty() { &self.provider } else { &self.naming_provider };
        match ai.as_str() {
            "" => None,
            "apple-intelligence" => Some("外には送りませんが、直す前提の出来です。"),
            _ => Some("会話の抜粋と、プロジェクトが分からない候補ではクライアント名・プロジェクト名の一覧を、その AI に送ります。"),
        }
    }

    /// Provider status for the saved configuration (resolving executables may run `--version`).
    fn refresh_status(&mut self, cx: &mut Context<Self>) {
        let app_config = self.saved.app_config();
        let task = cx.background_spawn(async move { provider_from_config(&app_config).status() });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |this, cx| {
                this.status = Some(status);
                cx.notify();
            });
        })
        .detach();
    }

    fn load_models(&mut self, cx: &mut Context<Self>) {
        if self.models_loading {
            return;
        }
        self.models_loading = true;
        let exe = self.saved.ai_codex_executable.clone();
        let home = dirs::home_dir().unwrap_or_default();
        let task = cx.background_spawn(async move { codex_models(&exe, &home, &default_codex_home(&home)) });
        cx.spawn(async move |this, cx| {
            let catalog = task.await;
            let _ = this.update(cx, |this, cx| {
                this.models_loading = false;
                this.models = Some(catalog);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn start_models(&mut self, cx: &mut Context<Self>) {
        self.load_models(cx);
        if self._models_timer.is_none() {
            self._models_timer = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(MODELS_REFRESH).await;
                if this.update(cx, |this, cx| this.load_models(cx)).is_err() {
                    break;
                }
            }));
        }
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.saved.clone();
        self.provider = s.ai_provider.clone();
        self.codex_model = s.ai_codex_model.clone();
        self.codex_executable.update(cx, |i, cx| i.set_value(s.ai_codex_executable.clone(), window, cx));
        self.command_executable.update(cx, |i, cx| i.set_value(s.ai_command_executable.clone(), window, cx));
        self.command_args.update(cx, |i, cx| i.set_value(s.ai_command_args.join("\n"), window, cx));
        self.candidates_enabled = s.candidates_enabled;
        self.candidate_naming = s.candidate_naming;
        self.naming_provider = s.candidate_naming_provider.clone();
        let guides = saved_guides(&self.state, cx);
        self.title_guide.update(cx, |t, cx| t.set_value(guides.0.clone(), window, cx));
        self.memo_guide.update(cx, |t, cx| t.set_value(guides.1.clone(), window, cx));
        self.guides_shown = guides;
        self.save_error = None;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.validation(cx).is_some() || self.saving {
            return;
        }
        self.saving = true;
        // One 「変更を保存」 saves both: the config file and the guides in the DB.
        let api = self.state.read(cx).api.clone();
        let config = self.config_dirty(cx).then(|| api.save_config(self.draft(cx)));
        let (title, memo) = self.guides(cx);
        let guides = self.guides_dirty(cx).then(|| api.update_settings(SettingsPatch { candidate_title_guide: Some(title), candidate_memo_guide: Some(memo), ..Default::default() }));
        cx.spawn(async move |this, cx| {
            let config = match config {
                Some(f) => Some(f.await),
                None => None,
            };
            let guides = match guides {
                Some(f) => Some(f.await),
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                let mut errors = vec![];
                let mut saved_any = false;
                match config {
                    Some(Ok(c)) => {
                        let codex_changed = c.ai_codex_executable != this.saved.ai_codex_executable;
                        // The running app reads naming's switch from its state and naming's AI from
                        // the file: put the new config into the state now, not when the re-read ends.
                        let app_config = c.app_config();
                        this.state.update(cx, |s, cx| {
                            if let Some(d) = s.data.as_mut() {
                                d.config = app_config;
                            }
                            cx.notify();
                        });
                        this.saved = c;
                        this.refresh_status(cx);
                        if this.provider == "codex" && (codex_changed || this.models.is_none()) {
                            this.start_models(cx);
                        }
                        saved_any = true;
                    }
                    Some(Err(e)) => errors.push(e.message),
                    None => {}
                }
                match guides {
                    Some(Ok(s)) => {
                        this.guides_shown = (s.candidate_title_guide.clone(), s.candidate_memo_guide.clone());
                        // The saved guides reach the state now too: the editors' follower (and
                        // 「変更あり」) must not see the old ones while the app re-reads.
                        this.state.update(cx, |st, cx| {
                            if let Some(d) = st.data.as_mut() {
                                d.settings = s;
                            }
                            cx.notify();
                        });
                        saved_any = true;
                    }
                    Some(Err(e)) => errors.push(e.message),
                    None => {}
                }
                this.save_error = (!errors.is_empty()).then(|| errors.join(" "));
                if saved_any {
                    this.state.update(cx, |s, cx| s.refresh_all(cx));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The model select: Codex's default, the catalog's models, and the chosen model when the
    /// catalog does not list it. Rebuilt when those change; picking one is a change to save.
    fn sync_model_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut choices = vec![(String::new(), "Codexの既定モデル".to_string())];
        choices.extend(self.models.iter().flat_map(|c| c.models.iter().cloned()));
        if !self.codex_model.is_empty() && !choices.iter().any(|(id, _)| *id == self.codex_model) {
            choices.push((self.codex_model.clone(), self.codex_model.clone()));
        }
        if self.model_select.is_none() || choices != self.model_choices {
            let at = choices.iter().position(|(id, _)| *id == self.codex_model).map(IndexPath::new);
            let items: Vec<ModelItem> = choices.iter().map(|(id, label)| ModelItem { id: id.clone(), label: label.clone().into() }).collect();
            let select = cx.new(|cx| SelectState::new(items, at, window, cx));
            cx.subscribe(&select, |this, _, ev: &SelectEvent<Vec<ModelItem>>, cx| {
                if let SelectEvent::Confirm(Some(id)) = ev {
                    this.codex_model = id.clone();
                    cx.notify();
                }
            })
            .detach();
            (self.model_select, self.model_choices) = (Some(select), choices);
        } else if let Some(select) = self.model_select.clone()
            && select.read(cx).selected_value() != Some(&self.codex_model)
        {
            // 変更を破棄 put the saved model back.
            let model = self.codex_model.clone();
            select.update(cx, |s, cx| s.set_selected_value(&model, window, cx));
        }
    }

    /// The naming items under the candidates switch: faded and fixed while candidates are off.
    fn render_naming(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let locked = !self.candidates_enabled;
        let naming = div().flex().child(crate::ui::controls::group(&p).children([(true, "candidate-naming-on", "付ける"), (false, "candidate-naming-off", "付けない")].map(|(on, id, label)| {
            crate::ui::controls::button(&p, id, self.candidate_naming == on, false).debug_selector(move || id.into()).child(label).when(!locked, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    this.candidate_naming = on;
                    cx.notify();
                }))
            })
        })));
        let choices = std::iter::once(&("", "上の設定と同じ")).chain(offered_providers());
        let providers = div().flex().child(crate::ui::controls::group(&p).children(choices.map(|(key, label)| {
            let id = if key.is_empty() { "candidate-naming-provider-same".to_string() } else { format!("candidate-naming-provider-{key}") };
            let sel = id.clone();
            let key = key.to_string();
            crate::ui::controls::button(&p, SharedString::from(id), self.naming_provider == key, false).debug_selector(move || sel.clone()).child(*label).when(!locked, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    this.naming_provider = key.clone();
                    cx.notify();
                }))
            })
        })));
        let provider_control = div().flex().flex_col().gap_2().child(providers).when_some(self.naming_note(), |d, note| {
            d.child(div().debug_selector(|| "candidate-naming-note".into()).text_xs().text_color(p.text_muted).child(note))
        });
        let guide = |id: &'static str, area: &Entity<TextareaState>| div().debug_selector(move || id.into()).h(px(80.)).child(Textarea::new(area).h_full().disabled(locked));
        div()
            .flex()
            .flex_col()
            .gap_5()
            .when(locked, |d| d.opacity(0.4))
            .child(form::field(p, "ai-field-candidate-naming", "候補にタイトルとメモを付ける", "候補ごとに、AI が会話の抜粋からタイトルとメモを考えます。", naming))
            .child(form::field(p, "ai-field-candidate-naming-provider", "名前付けに使う AI", "上の設定と別の AI を使うときに選びます。", provider_control))
            .child(form::field(p, "ai-field-candidate-title-guide", "タイトルの書き方", "AI にタイトルの付け方を伝えます。", guide("candidate-title-guide", &self.title_guide)))
            .child(form::field(p, "ai-field-candidate-memo-guide", "メモの書き方", "AI にメモの書き方を伝えます。空にすると、メモは作りません。", guide("candidate-memo-guide", &self.memo_guide)))
    }

    fn render_codex(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let detail = match (&self.models, self.models_loading) {
            (Some(c), _) => c.detail.clone(),
            (None, true) => "Codexのモデル一覧を取得しています…".into(),
            (None, false) => String::new(),
        };
        form::section(p, "ai-section-codex", "Codex", "利用するモデルと実行環境を設定します。", false)
            .child(form::field(p, 
                "ai-field-codex-model",
                "モデル",
                "Codexから取得した候補から選びます。既定ではCodex側の既定モデルを使います。",
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().debug_selector(|| "ai-codex-model".into()).w(px(320.)).children(self.model_select.as_ref().map(Select::new)))
                            .child(form::button(p, "codex-models-refresh", "更新", false, !self.models_loading).on_click(cx.listener(|this, _, _, cx| this.load_models(cx)))),
                    )
                    .child(div().text_xs().text_color(p.text_muted).child(detail))
                    .child(div().text_xs().text_color(p.text_muted).child("実行ファイルの変更を保存すると、そのCodexから候補を取得します。")),
            ))
            .child(form::field(p, 
                "ai-field-codex-executable",
                "codex実行ファイル",
                "空欄ではPATHとChatGPTアプリから新しいバージョンを自動検出します。",
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().w_full().child(Input::new(&self.codex_executable)))
                    .child(div().text_xs().text_color(p.text_muted).child("Codexの既存のログインを再利用し、TrackはAPIキーを保存しません。")),
            ))
    }
}

impl Render for AiSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if self.provider == "codex" {
            self.sync_model_select(window, cx);
        }
        let dirty = self.dirty(cx);
        let validation = self.validation(cx);
        let error = validation.map(str::to_string).or(self.save_error.clone());
        let can_save = dirty && validation.is_none() && !self.saving;
        // One choice: the toolbar's segmented control.
        let providers = div().flex().child(crate::ui::controls::group(&p).children(offered_providers().map(|(key, label)| {
            let on = self.provider == *key;
            let id = format!("ai-provider-{key}");
            let sel = id.clone();
            let key = key.to_string();
            crate::ui::controls::button(&p, SharedString::from(id), on, false)
                .debug_selector(move || sel.clone())
                .child(*label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.provider = key.clone();
                    if this.provider == "codex" && this.models.is_none() {
                        this.start_models(cx);
                    }
                    cx.notify();
                }))
        })));
        let mut root = div().child(
            form::section(p, "ai-section-provider", "生成プロバイダー", "メモタイトルと週報の生成に共通で使う実行環境です。", true)
                .child(form::field(p, "ai-field-provider", "プロバイダー", "利用するAI環境を選択します。", providers)),
        );
        root = match self.provider.as_str() {
            "codex" => root.child(self.render_codex(cx)),
            "custom-command" => root.child(
                form::section(p, "ai-section-command", "カスタムコマンド", "任意のローカルコマンドをAI処理に利用します。", false)
                    .child(form::field(p, "ai-field-command-executable", "実行ファイル", "AI処理に使用するコマンドの絶対パスです。", div().w_full().child(Input::new(&self.command_executable))))
                    .child(form::field(p, 
                        "ai-field-command-args",
                        "引数",
                        "コマンドへ渡す引数を1行に1つ入力します。",
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(div().h(px(100.)).child(Textarea::new(&self.command_args).h_full()))
                            .child(div().text_xs().text_color(p.text_muted).child(
                                "シェルは使わず、プロンプトを標準入力へ渡します。認証はコマンド側の既存設定を使います。利用するサービスの規約とライセンスは、ご自身で確認してください。",
                            )),
                    )),
            ),
            "apple-intelligence" => root.child(
                form::section(p, "ai-section-apple", "Apple Intelligence", "Appleの端末内モデルを使うための設定です。", false)
                    .child(form::field(p, "ai-field-apple", "利用方法", "Appleの端末内モデルを利用します。", div().text_sm().text_color(p.text).child("macOS 26以降で利用できます。APIキーや外部通信は不要です。"))),
            ),
            // Nothing chosen yet (Windows starts this way).
            _ => root.child(div().debug_selector(|| "ai-unset".into()).mt_2().text_sm().text_color(p.text_muted).child("生成に使う方法をまだ選んでいません。上のプロバイダーから選んでください。")),
        };
        // 会話からの候補: on or off, the same segmented control as the provider.
        let candidates = div().flex().child(crate::ui::controls::group(&p).children([(true, "candidates-enabled-on", "出す"), (false, "candidates-enabled-off", "出さない")].map(|(on, id, label)| {
            crate::ui::controls::button(&p, id, self.candidates_enabled == on, false).debug_selector(move || id.into()).child(label).on_click(cx.listener(move |this, _, _, cx| {
                this.candidates_enabled = on;
                cx.notify();
            }))
        })));
        root = root.child(
            form::section(p, "ai-section-candidates", "会話からの候補", "Claude Code と Codex の会話ログを読み、まだ登録していない稼働をカレンダーに候補として出します。", false)
                .child(form::field(
                    p,
                    "ai-field-candidates",
                    "AI との会話から候補を出す",
                    "読むのはこの端末の中の会話ログだけです。外には何も送りません。",
                    candidates,
                ))
                .child(self.render_naming(cx)),
        );
        let status = (!dirty).then(|| self.status.clone()).flatten();
        root.when(validation.is_some() || status.is_some(), |d| {
            d.child(form::section(p, "ai-section-status", "状態", "現在の設定でAI機能を利用できるか確認します。", false).when_some(status, |d, s| {
                d.child(form::field(p, 
                    "ai-field-status",
                    "接続状態",
                    "",
                    div()
                        .debug_selector(|| "ai-status".into())
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .text_sm()
                        .when(s.available, |d| d.bg(p.success_bg).text_color(p.success))
                        .when(!s.available, |d| d.bg(p.warning_bg).text_color(p.warning_text)) // keep: a status, not an error
                        .child(s.detail),
                ))
            }))
        })
        .child(form::actions(p, 
            Actions { prefix: "ai", dirty, saving: self.saving, error: error.as_deref() },
            form::button(p, "ai-discard", "変更を破棄", false, !self.saving).on_click(cx.listener(|this, _, w, cx| this.reset(w, cx))),
            form::button(p, "ai-save", if self.saving { "保存中…" } else { "変更を保存" }, true, can_save).on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        ))
    }
}
