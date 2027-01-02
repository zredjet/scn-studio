//! 設定 DB エントリ・変数・型定義・素材カタログ・企画書・アイデアメモ・あらすじの編集（T8-14 / D107）。

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use super::io::error;
use super::*;
use crate::merge::merge_text;
use crate::projectedit::{SettingEdit, edit_project_toml};
use crate::scaffold::{CONCEPT_TEMPLATE, FORESHADOW_TYPE_TEXT};
use scn_lang::assets::{CATALOG_FILE, CatalogEditError, add_entry, assets_relative, set_file};
use scn_lang::bible::{
    FORESHADOW_TYPE, body_of, front_fields, has_front, has_unterminated_front, set_body, set_field,
    yaml_scalar,
};
use scn_lang::concept::CONCEPT_FILE;
use scn_lang::flowedit::{StubMeta, meta_value};
use scn_lang::ideas::{
    ADOPTED, IDEAS_DIR, Promotion, UNSORTED, is_idea_path, new_idea_file, new_idea_text,
};
use scn_lang::project::{ProjectError, parse_entry_type, without_bom, write_source};
use scn_lang::project_buffers::{DiskRead as Disk, read_disk};
use scn_lang::provenance::{
    AI, PROVENANCE_FILE, Record, append_provenance, now as provenance_now, read_provenance,
    reset_field_records,
};
use scn_lang::synopsis::{
    PLOT_DIR, Synopses, is_plot_path, new_synopsis_file, new_synopsis_text, read_synopses,
};
use scn_lang::typedef::{TypeEdit, TypeSource, edit_type, retitle_type};
use scn_lang::vardecl::{add_decl, set_decl_field};

impl Workspace {
    /// 未登録の話者（W202）を、設定DBのキャラクターとして登録する（T1-8、D047）。キャラクターの型で
    /// [`Workspace::create_entry`] を呼ぶ。
    pub fn register_character(&mut self, id: &str, name: &str) -> Result<String, ProjectError> {
        let type_id = self.buffers.project().bible.character_type().to_owned();
        self.create_entry(&type_id, id, name)
    }

    // ---- 設定DBと変数（T1-10、D049） ----

    /// エントリの1つの項目の値を書き換える（[`set_field`]、人の編集として `ai-edited` を記録する）。
    /// `seen` は、フロントが知っているディスクの内容。外部で変わっていても、その項目が外部で変わっていなければ、
    /// 今の内容に重ねて書く。その項目も外で変わっていれば書かずに [`EntryEdit::Conflict`] を返す。
    pub fn set_entry_field(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        self.set_entry_field_inner(file, key, value, seen, true)
    }

    /// 外部エージェント（MCP 等）による項目更新。人の編集（`ai-edited`）は記録しない。
    #[doc(hidden)]
    pub fn set_entry_field_as_agent(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        self.set_entry_field_inner(file, key, value, seen, false)
    }

    fn set_entry_field_inner(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
        record_human_edit: bool,
    ) -> Result<EntryEdit, ProjectError> {
        let path = self.entry_path(file)?;
        let current = self.read_settings_file(&path)?;
        if current != seen {
            let before = front_fields(seen).ok().and_then(|f| f.get(key).cloned());
            let now = front_fields(&current)
                .ok()
                .and_then(|f| f.get(key).cloned());
            if before != now {
                return Ok(EntryEdit::Conflict { text: current });
            }
        }
        match set_field(&current, key, value) {
            Ok(text) => {
                self.write_settings_file(file, &text)?;
                if record_human_edit {
                    self.record_edited_ai_fields(file, &current, &text);
                }
                Ok(EntryEdit::Saved { text })
            }
            Err(e) => Ok(EntryEdit::Unsupported {
                message: e.to_string(),
            }),
        }
    }

    /// エントリの本文（フロントマターの後ろ）を書き換える。外部で変わっていても、本文が外部で変わっていなければ
    /// 今の内容に重ねて書く。本文も外部で変わっていれば書かずに [`EntryEdit::Conflict`] を返す。
    pub fn set_entry_body(
        &mut self,
        file: &str,
        body: &str,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        self.set_entry_body_inner(file, body, seen, true)
    }

    /// 外部エージェント（MCP 等）による本文更新。人の編集（`ai-edited`）は記録しない。
    #[doc(hidden)]
    pub fn set_entry_body_as_agent(
        &mut self,
        file: &str,
        body: &str,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        self.set_entry_body_inner(file, body, seen, false)
    }

    fn set_entry_body_inner(
        &mut self,
        file: &str,
        body: &str,
        seen: &str,
        record_human_edit: bool,
    ) -> Result<EntryEdit, ProjectError> {
        let path = self.entry_path(file)?;
        let current = self.read_settings_file(&path)?;
        if has_unterminated_front(&current) {
            return Ok(EntryEdit::Unsupported {
                message: "フロントマターが閉じられていないため本文を更新できません".to_owned(),
            });
        }
        let mut body = body.to_owned();
        if current != seen && body_of(&current) != body_of(seen) {
            // 外部でも本文が変わった：3方向でマージし（T2-7、D058）、競合しなければ書く。
            let lf = |text: &str| text.replace("\r\n", "\n");
            let merged = merge_text(&lf(body_of(seen)), &lf(&body), &lf(body_of(&current)));
            match merged.resolve(&[]) {
                Some(text) => body = text,
                None => return Ok(EntryEdit::Conflict { text: current }),
            }
        }
        let orig_has_front = has_front(&current);
        let orig_fields = if orig_has_front {
            front_fields(&current).ok()
        } else {
            None
        };
        let text = set_body(&current, &body);
        if has_unterminated_front(&text)
            || has_front(&text) != orig_has_front
            || (orig_has_front && orig_fields.is_some() && front_fields(&text).ok() != orig_fields)
        {
            return Ok(EntryEdit::Unsupported {
                message: "本文の書き換えでフロントマター構造が変わるため保存を中止しました"
                    .to_owned(),
            });
        }
        self.write_settings_file(file, &text)?;
        if record_human_edit {
            self.record_edited_ai_fields(file, &current, &text);
        }
        Ok(EntryEdit::Saved { text })
    }

    /// エントリのファイル全体を書く（ソース表示）。`seen` が今の内容と違えば（外部で変わった）、書かずに
    /// [`EntryEdit::Conflict`] を返す。`seen` が `None` なら上書きする（人が「上書きする」を選んだ）。
    /// 改行は、今のファイルの改行にそろえる（画面の入力欄は `\n` で返すため）。
    pub fn write_entry_source(
        &mut self,
        file: &str,
        text: &str,
        seen: Option<&str>,
    ) -> Result<EntryEdit, ProjectError> {
        let path = self.entry_path(file)?;
        let current = self.read_settings_file(&path)?;
        if seen.is_some_and(|seen| seen != current) {
            return Ok(EntryEdit::Conflict { text: current });
        }
        let text = same_newlines(&current, text);
        self.write_settings_file(file, &text)?;
        self.record_edited_ai_fields(file, &current, &text);
        Ok(EntryEdit::Saved { text })
    }

    /// エントリを新しく作る：`bible/entries/<型>/<id>.md` に、`id` と `name` だけのフロントマターを書き、
    /// 設定を読み直す。型は型定義のある型か、キャラクターの型。`id` は英数字と `_`（変数の名前空間や
    /// 立ち絵の差分のキーにもなるため）。書いたファイルのパスを返す。
    pub fn create_entry(
        &mut self,
        type_id: &str,
        id: &str,
        name: &str,
    ) -> Result<String, ProjectError> {
        self.create_entry_with_body(type_id, id, name, "")
    }

    /// エントリを新しく作り、本文（フロントマターの後ろ）に `body` を書く（[`Self::create_entry`]）。
    fn create_entry_with_body(
        &mut self,
        type_id: &str,
        id: &str,
        name: &str,
        body: &str,
    ) -> Result<String, ProjectError> {
        let file = self.check_new_entry(type_id, id, name, false)?;
        let dir = format!("bible/entries/{type_id}");
        let invalid = |message: &str| {
            error(
                &self.buffers.root().join(&dir),
                io::ErrorKind::InvalidInput,
                message,
            )
        };
        let name = name.trim();
        // `0x1F`・`1e3`・`null` のように、素のままでは文字列として読めないIDは引用して書く。
        let text = set_field(
            &format!("---\nid: {}\n---\n", yaml_scalar(id)),
            "name",
            &serde_json::Value::String(name.to_owned()),
        )
        .map_err(|e| invalid(&e.to_string()))?;
        let text = if body.is_empty() {
            text
        } else {
            set_body(&text, body)
        };
        let folder = self.buffers.root().join(&dir);
        scn_lang::project::ensure_inside_root(self.buffers.root(), &folder)?;
        fs::create_dir_all(&folder).map_err(|source| ProjectError::Write {
            path: folder,
            source,
        })?;
        self.write_settings_file(&file, &text)?;
        self.reset_stale_fields(&file);
        Ok(file)
    }

    /// 新しいエントリを作れるかを確認し、書くパスを返す（[`Self::create_entry`]）。`type_to_come` なら、型の定義が
    /// まだ無くてもよい（伏線への昇格で、標準の定義を先に作るとき）。
    pub(super) fn check_new_entry(
        &self,
        type_id: &str,
        id: &str,
        name: &str,
        type_to_come: bool,
    ) -> Result<String, ProjectError> {
        let bible = &self.buffers.project().bible;
        let dir = format!("bible/entries/{type_id}");
        let invalid = |message: &str| {
            error(
                &self.buffers.root().join(&dir),
                io::ErrorKind::InvalidInput,
                message,
            )
        };
        let known = type_to_come
            || bible.types.iter().any(|t| t.id == type_id)
            || type_id == bible.character_type();
        if !known || type_id.is_empty() || type_id.starts_with('.') || type_id.contains(['/', '\\'])
        {
            return Err(invalid("型の定義（bible/types/<型>.yaml）の無い型です"));
        }
        if id.is_empty()
            || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || scn_lang::i18n::is_windows_reserved_name(id)
        {
            return Err(invalid(
                "IDは英数字と _ で書きます（Windows 予約名は使えません）",
            ));
        }
        let name = name.trim();
        if name.is_empty() || name.contains(['\n', '\r']) {
            return Err(invalid("名前が空か、改行を含んでいます"));
        }
        let file = format!("{dir}/{id}.md");
        let path = self.buffers.root().join(&file);
        let taken = bible
            .entries
            .iter()
            .any(|e| e.type_id == type_id && e.id == id);
        if taken || path.exists() {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "同じIDのエントリがあります",
            ));
        }
        Ok(file)
    }

    /// `variables.yaml` の内容（無ければ `None`）。
    pub fn variables_text(&self) -> Result<Option<String>, ProjectError> {
        let path = self.buffers.root().join(VARIABLES_FILE);
        match read_disk(&path) {
            Disk::Text(text) => Ok(Some(text)),
            Disk::Missing => Ok(None),
            Disk::Unreadable => Err(error(
                &path,
                io::ErrorKind::InvalidData,
                "UTF-8で読めません",
            )),
        }
    }

    /// `variables.yaml` を書く（変数の宣言はテキストで直す。フォームはフェーズ2）。`seen` が今の内容（無ければ
    /// 空の文字列）と違えば、書かずに [`EntryEdit::Conflict`] を返す。`None` なら上書きする。
    pub fn write_variables(
        &mut self,
        text: &str,
        seen: Option<&str>,
    ) -> Result<EntryEdit, ProjectError> {
        let current = self.variables_text()?.unwrap_or_default();
        if seen.is_some_and(|seen| seen != current) {
            return Ok(EntryEdit::Conflict { text: current });
        }
        let text = same_newlines(&current, text);
        self.write_settings_file(VARIABLES_FILE, &text)?;
        Ok(EntryEdit::Saved { text })
    }

    /// 変数の宣言の1つの項目を直す（フォーム。T2-10、D061）。`seen` は画面が知っている内容で、外部で変わって
    /// いても、その宣言のその項目が外部で変わっていなければ、今の内容に重ねて書く。変わっていれば
    /// [`EntryEdit::Conflict`]。直したキーの行のほかを変えずに書けなければ [`EntryEdit::Unsupported`]。
    pub fn set_variable_field(
        &mut self,
        key: &str,
        field: &str,
        value: &serde_json::Value,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        let current = self.variables_text()?.unwrap_or_default();
        if current != seen {
            let of = |text: &str| -> Option<serde_json::Value> {
                let doc: yaml_serde::Value = yaml_serde::from_str(without_bom(text)).ok()?;
                let doc = serde_json::to_value(doc).ok()?;
                let bare = key.strip_prefix("flag.").unwrap_or(key);
                doc.get(key)
                    .or_else(|| doc.get(bare))
                    .and_then(|d| d.get(field))
                    .cloned()
            };
            if of(seen) != of(&current) {
                return Ok(EntryEdit::Conflict { text: current });
            }
        }
        match set_decl_field(&current, key, field, value) {
            Ok(text) => {
                self.write_settings_file(VARIABLES_FILE, &text)?;
                Ok(EntryEdit::Saved { text })
            }
            Err(e) => Ok(EntryEdit::Unsupported {
                message: e.to_string(),
            }),
        }
    }

    /// `project.toml` のキーを直す（環境設定の「この作品」のページ。T4-25）。コメントと並びを残し、正しくない値や、
    /// 書くと新しい診断が出る内容は書かずに `Unsupported` で理由を返す（[`crate::projectedit`]）。書いたら設定を
    /// 読み直す（台詞の括弧が変われば、本文の読み方も変わる）。
    pub fn set_project_settings(
        &mut self,
        edits: &[SettingEdit],
    ) -> Result<EntryEdit, ProjectError> {
        let current = self.read_settings_file(&self.buffers.root().join("project.toml"))?;
        match edit_project_toml(&current, edits) {
            Ok(text) => {
                self.write_settings_file("project.toml", &text)?;
                Ok(EntryEdit::Saved { text })
            }
            Err(message) => Ok(EntryEdit::Unsupported { message }),
        }
    }

    /// 変数を宣言する（フォーム。T2-10、D061）。ファイルが無ければ作る。
    pub fn add_variable(
        &mut self,
        key: &str,
        ty: &str,
        values: &[String],
    ) -> Result<EntryEdit, ProjectError> {
        let current = self.variables_text()?.unwrap_or_default();
        let text = add_decl(&current, key, ty, values).map_err(ProjectError::Refused)?;
        self.write_settings_file(VARIABLES_FILE, &text)?;
        Ok(EntryEdit::Saved { text })
    }

    /// 型定義のファイルのパス（`bible/types/<型>.yaml`）。型のIDが正しくなければ拒否する。
    fn type_path(&self, type_id: &str) -> Result<String, ProjectError> {
        if type_id.is_empty()
            || type_id.starts_with('.')
            || type_id.contains(['/', '\\'])
            || !type_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(ProjectError::Refused(
                "型のIDは英数字と _ で書きます".to_owned(),
            ));
        }
        Ok(format!("bible/types/{type_id}.yaml"))
    }

    /// 型定義のファイルの内容（T2-10）。
    pub fn type_text(&self, type_id: &str) -> Result<String, ProjectError> {
        let file = self.type_path(type_id)?;
        self.read_settings_file(&self.buffers.root().join(file))
    }

    /// 型定義を編集する（フォーム。T2-10、D061。[`scn_lang::typedef`]）。`seen` が今の内容と違えば（外部で変わった）
    /// 書かずに [`EntryEdit::Conflict`]。直した行のほかを変えずに書けなければ [`EntryEdit::Unsupported`]。
    pub fn edit_type(
        &mut self,
        type_id: &str,
        edit: &TypeEdit,
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        let file = self.type_path(type_id)?;
        let current = self.read_settings_file(&self.buffers.root().join(&file))?;
        if current != seen {
            return Ok(EntryEdit::Conflict { text: current });
        }
        match edit_type(&current, edit) {
            Ok(text) => {
                self.write_settings_file(&file, &text)?;
                Ok(EntryEdit::Saved { text })
            }
            Err(e) => Ok(EntryEdit::Unsupported {
                message: e.to_string(),
            }),
        }
    }

    /// 型を作る（`bible/types/<型>.yaml`。T2-10）。もうあれば拒否する。`source` が空の型なら名前と空の `fields:` を、
    /// 型のテンプレートか今ある型なら、その内容を名前を替えて `builtin` を除いてコピーする（T4-9、D082。元とはつながら
    /// ない）。コピーした内容は書く前に読み直し、元と同じ項目を読めることを確認する。
    pub fn create_type(
        &mut self,
        type_id: &str,
        name: &str,
        source: &TypeSource,
    ) -> Result<String, ProjectError> {
        let file = self.type_path(type_id)?;
        let name = name.trim();
        if name.is_empty() || name.contains(['\n', '\r']) {
            return Err(ProjectError::Refused("型の名前を1行で書きます".to_owned()));
        }
        let path = self.buffers.root().join(&file);
        if path.exists()
            || self
                .buffers
                .project()
                .bible
                .types
                .iter()
                .any(|t| t.id == type_id)
        {
            return Err(ProjectError::Refused(format!(
                "型 {type_id} はもうあります"
            )));
        }
        let text = match source {
            TypeSource::Empty => format!("name: {}\nfields:\n", yaml_scalar(name)),
            TypeSource::Template { id } => {
                let template = crate::scaffold::type_template(id).ok_or_else(|| {
                    ProjectError::Refused(format!("型のテンプレート {id} はありません"))
                })?;
                let char_type = self.buffers.project().bible.character_type();
                let source_text =
                    if id == scn_lang::relations::RELATIONSHIP_TYPE && char_type != "character" {
                        template
                            .text
                            .replace("ref<character>", &format!("ref<{char_type}>"))
                    } else {
                        template.text.to_owned()
                    };
                copied_type(&source_text, type_id, name)?
            }
            TypeSource::Type { id } => {
                let source_path = self.buffers.root().join(self.type_path(id)?);
                if !source_path.is_file() {
                    return Err(ProjectError::Refused(format!(
                        "型 {id} の定義（bible/types/{id}.yaml）がありません"
                    )));
                }
                let source_text = self.read_settings_file(&source_path)?;
                copied_type(&source_text, type_id, name)?
            }
        };
        let dir = self.buffers.root().join("bible/types");
        fs::create_dir_all(&dir).map_err(|source| ProjectError::Write { path: dir, source })?;
        self.write_settings_file(&file, &text)?;
        Ok(file)
    }

    /// 相関図から新しい関係エントリを原子的に作成する（T5-14、D100）。
    /// 関係型がまだ無ければ標準テンプレートから型も同時に作成し（カスタムキャラ型 ID も自動反映）、
    /// 途中で失敗した場合は作成した型ファイルを巻き戻す。
    #[allow(clippy::too_many_arguments)]
    pub fn create_relationship(
        &mut self,
        id: &str,
        from: &str,
        to: &str,
        kind: &str,
        from_view: Option<&str>,
        to_view: Option<&str>,
    ) -> Result<String, ProjectError> {
        let char_type = self.buffers.project().bible.character_type().to_owned();
        let char_name = |cid: &str| -> Option<String> {
            self.buffers
                .project()
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == char_type && e.id == cid)
                .map(|e| {
                    e.fields
                        .get("name")
                        .and_then(scn_lang::bible::scalar_text)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| e.id.clone())
                })
        };
        let Some(from_name) = char_name(from) else {
            return Err(ProjectError::Refused(format!(
                "人物 {from} が設定DBに見つかりません"
            )));
        };
        let Some(to_name) = char_name(to) else {
            return Err(ProjectError::Refused(format!(
                "相手 {to} が設定DBに見つかりません"
            )));
        };

        let existing_rel_type = self
            .project()
            .bible
            .types
            .iter()
            .find(|t| {
                t.id == scn_lang::relations::RELATIONSHIP_TYPE
                    && scn_lang::relations::is_relationship_type(t, &char_type)
            })
            .or_else(|| {
                self.buffers
                    .project()
                    .bible
                    .types
                    .iter()
                    .find(|t| scn_lang::relations::is_relationship_type(t, &char_type))
            })
            .map(|t| t.id.clone());

        let (type_id, needs_type) = match existing_rel_type {
            Some(tid) => (tid, false),
            None => (scn_lang::relations::RELATIONSHIP_TYPE.to_owned(), true),
        };

        let entry_name = format!("{from_name}と{to_name}");
        // ディスクへ書き込む前に ID 重複・書式・パス安全性をすべて検証する。
        let file = self.check_new_entry(&type_id, id, &entry_name, needs_type)?;
        let dir = format!("bible/entries/{type_id}");
        let invalid = |message: &str| {
            error(
                &self.buffers.root().join(&dir),
                io::ErrorKind::InvalidInput,
                message,
            )
        };

        let mut text = format!("---\nid: {}\n---\n", yaml_scalar(id));
        let mut pairs: Vec<(&str, String)> = vec![
            ("name", entry_name),
            ("from", from.to_owned()),
            ("to", to.to_owned()),
        ];
        if !kind.trim().is_empty() {
            pairs.push(("kind", kind.trim().to_owned()));
        }
        if let Some(v) = from_view.map(str::trim).filter(|s| !s.is_empty()) {
            pairs.push(("from_view", v.to_owned()));
        }
        if let Some(v) = to_view.map(str::trim).filter(|s| !s.is_empty()) {
            pairs.push(("to_view", v.to_owned()));
        }
        for (k, v) in pairs {
            text = set_field(&text, k, &serde_json::Value::String(v))
                .map_err(|e| invalid(&e.to_string()))?;
        }

        // 必要なら型を先に作る（失敗時やエントリ書込失敗時は型ファイルを巻き戻す）。
        let created_type_file = if needs_type {
            Some(self.create_type(
                &type_id,
                "関係",
                &TypeSource::Template {
                    id: scn_lang::relations::RELATIONSHIP_TYPE.to_owned(),
                },
            )?)
        } else {
            None
        };

        let folder = self.buffers.root().join(&dir);
        let write_result = fs::create_dir_all(&folder)
            .map_err(|source| ProjectError::Write {
                path: folder,
                source,
            })
            .and_then(|()| self.write_settings_file(&file, &text));

        if let Err(err) = write_result {
            if let Some(type_file) = created_type_file {
                let _ = fs::remove_file(self.buffers.root().join(&type_file));
                let _ = self.reload_settings();
            }
            return Err(err);
        }
        self.reset_stale_fields(&file);
        Ok(file)
    }

    // ---- 素材カタログ（T2-3、D054） ----

    /// 素材カタログのテキスト（無ければ `None`）。
    pub fn catalog_text(&self) -> Result<Option<String>, ProjectError> {
        let path = self.buffers.root().join(CATALOG_FILE);
        match read_disk(&path) {
            Disk::Text(text) => Ok(Some(text)),
            Disk::Missing => Ok(None),
            Disk::Unreadable => Err(error(
                &path,
                io::ErrorKind::InvalidData,
                "UTF-8で読めません",
            )),
        }
    }

    /// 今のカタログに `edit` を適用して書く（無ければ作る）。変わらなければ書かない。外部の変更と競合しないよう、
    /// いつも今のディスクの内容に適用する（足すか1行を差し替えるだけで、ほかの行は変えないため）。
    fn edit_catalog(
        &mut self,
        edit: impl FnOnce(&str) -> Result<String, CatalogEditError>,
    ) -> Result<CatalogEdit, ProjectError> {
        let current = self.catalog_text()?.unwrap_or_default();
        let text = match edit(&current) {
            Ok(text) => text,
            Err(e) => {
                return Ok(CatalogEdit::Unsupported {
                    message: e.message(),
                });
            }
        };
        if text == current {
            return Ok(CatalogEdit::Unchanged);
        }
        let dir = self.buffers.root().join("assets");
        fs::create_dir_all(&dir).map_err(|source| ProjectError::Write {
            path: dir.clone(),
            source,
        })?;
        let catalog_path = self.buffers.root().join(CATALOG_FILE);
        self.ensure_inside_root(&catalog_path)?;
        let had_file = catalog_path.exists();
        write_source(self.buffers.root(), CATALOG_FILE, &text)?;
        if let Err(err) = self.reload_settings() {
            if had_file {
                let _ = write_source(self.buffers.root(), CATALOG_FILE, &current);
            } else {
                let _ = fs::remove_file(&catalog_path);
            }
            let _ = self.reload_settings();
            return Err(err);
        }
        self.buffers
            .settings_written_mut()
            .insert(CATALOG_FILE.to_owned(), text.clone());
        Ok(CatalogEdit::Saved { text })
    }

    /// カタログに意味名を足す（仮素材。[`add_entry`]）。まとめて足し、1回だけ書く。立ち絵の差分は、
    /// キャラクターが設定DBにあるときだけ足す。
    pub fn add_catalog_entries(&mut self, items: &[AssetKey]) -> Result<CatalogEdit, ProjectError> {
        let unknown = items.iter().find(|item| {
            item.kind == "expression"
                && !item
                    .character
                    .as_deref()
                    .is_some_and(|id| self.buffers.project().characters.iter().any(|c| c.id == id))
        });
        if let Some(item) = unknown {
            return Ok(CatalogEdit::Unsupported {
                message: format!(
                    "{} は設定DBに無いキャラクターなので、差分をカタログに足せません。先にキャラクターを登録してください",
                    item.character.as_deref().unwrap_or("（キャラクターなし）")
                ),
            });
        }
        self.edit_catalog(|text| {
            let mut text = text.to_owned();
            for item in items {
                text = add_entry(&text, &item.kind, item.character.as_deref(), &item.name)?;
            }
            Ok(text)
        })
    }

    /// カタログの意味名に、`assets/` の中のファイルを割り当てる（[`set_file`]）。`file` は選んだファイルの
    /// パス。`assets/` の外のファイルは割り当てない。
    pub fn assign_asset_file(
        &mut self,
        item: &AssetKey,
        file: &Path,
    ) -> Result<CatalogEdit, ProjectError> {
        let Some(relative) = assets_relative(file, self.buffers.root()) else {
            return Ok(CatalogEdit::Unsupported {
                message: "作品フォルダの assets/ の中のファイルを選んでください".to_owned(),
            });
        };
        self.edit_catalog(|text| {
            set_file(
                text,
                &item.kind,
                item.character.as_deref(),
                &item.name,
                &relative,
            )
        })
    }

    /// D&D で渡されたファイルを素材へ割り当てる（T5-12、D099）。
    /// `assets/` 内のファイルはそのまま割り当て、`assets/` 外のファイルは種別フォルダへ非破壊コピーしてから割り当てる。
    /// 未登録の意味名も（立ち絵は登録済みキャラであれば）カタログ追加と同時に割り当てる。
    pub fn import_and_assign_asset_file(
        &mut self,
        item: &AssetKey,
        source: &Path,
    ) -> Result<(CatalogEdit, Option<String>), ProjectError> {
        let Ok(meta) = fs::symlink_metadata(source) else {
            return Ok((
                CatalogEdit::Unsupported {
                    message: format!("ファイルが見つかりません：{}", source.display()),
                },
                None,
            ));
        };
        if meta.file_type().is_symlink() {
            return Ok((
                CatalogEdit::Unsupported {
                    message:
                        "シンボリックリンクではなく、実体の画像または音声ファイルをドロップしてください"
                            .to_owned(),
                },
                None,
            ));
        }
        if !meta.is_file() {
            return Ok((
                CatalogEdit::Unsupported {
                    message: "フォルダではなく、画像または音声ファイルをドロップしてください"
                        .to_owned(),
                },
                None,
            ));
        }
        if !scn_lang::assets::is_allowed_asset_extension(&item.kind, source) {
            let expected = match item.kind.as_str() {
                "background" | "expression" => "画像ファイル（png / jpg / webp / gif / avif）",
                "bgm" | "se" => "音声ファイル（ogg / mp3 / wav / m4a / flac / opus）",
                _ => "対応する素材ファイル",
            };
            return Ok((
                CatalogEdit::Unsupported {
                    message: format!("この素材には {expected} をドロップしてください"),
                },
                None,
            ));
        }
        if item.kind == "expression" {
            let registered = item.character.as_deref().is_some_and(|cid| {
                self.buffers
                    .project()
                    .characters
                    .iter()
                    .any(|c| c.id == cid)
            });
            if !registered {
                return Ok((
                    CatalogEdit::Unsupported {
                        message: "キャラクターが設定DBに未登録のため割り当てできません。先にキャラクターを登録してください"
                            .to_owned(),
                    },
                    None,
                ));
            }
        }

        let (relative, copied_rel, created_path) =
            if let Some(existing_rel) = assets_relative(source, self.buffers.root()) {
                (existing_rel, None, None)
            } else {
                let catalog_path = self.buffers.root().join(scn_lang::assets::CATALOG_FILE);
                if catalog_path.exists() {
                    self.ensure_inside_root(&catalog_path)?;
                }
                let catalog_text = self.catalog_text()?.unwrap_or_default();
                let subdir = match scn_lang::assets::target_subdir_for_import(
                    &item.kind,
                    item.character.as_deref(),
                    &catalog_text,
                ) {
                    Ok(dir) => dir,
                    Err(message) => return Ok((CatalogEdit::Unsupported { message }, None)),
                };
                let (dest_path, newly_created) =
                    match scn_lang::assets::copy_into_assets_non_destructive(
                        self.buffers.root(),
                        &subdir,
                        source,
                    ) {
                        Ok(pair) => pair,
                        Err(message) => return Ok((CatalogEdit::Unsupported { message }, None)),
                    };
                let Some(rel) = assets_relative(&dest_path, self.buffers.root()) else {
                    if newly_created {
                        let _ = fs::remove_file(&dest_path);
                    }
                    return Ok((
                        CatalogEdit::Unsupported {
                            message: "コピー先が assets/ の中として確認できませんでした".to_owned(),
                        },
                        None,
                    ));
                };
                let created = newly_created.then_some(dest_path);
                (rel.clone(), Some(format!("assets/{rel}")), created)
            };

        let edit_result = self.edit_catalog(|text| {
            match set_file(
                text,
                &item.kind,
                item.character.as_deref(),
                &item.name,
                &relative,
            ) {
                Ok(updated) => Ok(updated),
                Err(CatalogEditError::NotFound(_)) => {
                    let added = add_entry(text, &item.kind, item.character.as_deref(), &item.name)?;
                    set_file(
                        &added,
                        &item.kind,
                        item.character.as_deref(),
                        &item.name,
                        &relative,
                    )
                }
                Err(e) => Err(e),
            }
        });

        match edit_result {
            Ok(edit @ CatalogEdit::Saved { .. }) | Ok(edit @ CatalogEdit::Unchanged) => {
                Ok((edit, copied_rel))
            }
            Ok(edit @ CatalogEdit::Unsupported { .. }) => {
                if let Some(created) = created_path {
                    let _ = fs::remove_file(created);
                }
                Ok((edit, None))
            }
            Err(e) => {
                if let Some(created) = created_path {
                    let _ = fs::remove_file(created);
                }
                Err(e)
            }
        }
    }

    /// 企画書（`concept.md`）を、ひな形（`scn new` と同じ）で作る。もうあれば作らない。書いた内容を返す。
    pub fn create_concept(&mut self) -> Result<String, ProjectError> {
        let path = self.buffers.root().join(CONCEPT_FILE);
        if path.exists() {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "企画書（concept.md）はもうあります",
            ));
        }
        let text = CONCEPT_TEMPLATE.to_owned();
        self.write_settings_file(CONCEPT_FILE, &text)?;
        self.reset_stale_fields(CONCEPT_FILE);
        Ok(text)
    }

    /// アイデアメモを新しく作る：`ideas/idea-NNN.md`（使われていない最初の番号）に、`status: 未整理` と
    /// タグと本文を書く。書いたパスと内容を返す。
    pub fn create_idea(
        &mut self,
        body: &str,
        tags: &[String],
    ) -> Result<(String, String), ProjectError> {
        self.create_idea_as(body, tags, UNSORTED)
    }

    /// [`Self::create_idea`] の、状態を決めて作る形（プロット表示のネタ出しは採用。T4-38）。
    pub(super) fn create_idea_as(
        &mut self,
        body: &str,
        tags: &[String],
        status: &str,
    ) -> Result<(String, String), ProjectError> {
        self.create_idea_with_created(body, tags, status, None)
    }

    /// 状態と任意の `created` タイムスタンプを指定してアイデアメモを作成する（設定スナップショット用。T5-11）。
    pub(super) fn create_idea_with_created(
        &mut self,
        body: &str,
        tags: &[String],
        status: &str,
        created: Option<&str>,
    ) -> Result<(String, String), ProjectError> {
        let dir = self.buffers.root().join(IDEAS_DIR);
        if body.trim().is_empty() {
            return Err(error(
                &dir,
                io::ErrorKind::InvalidInput,
                "メモの本文が空です",
            ));
        }
        let tags: Vec<String> = tags
            .iter()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect();
        let text = new_idea_text(body, &tags)
            .and_then(|t| {
                if status == UNSORTED {
                    Ok(t)
                } else {
                    set_field(&t, "status", &serde_json::Value::String(status.to_owned()))
                }
            })
            .and_then(|t| match created {
                Some(stamp) => {
                    set_field(&t, "created", &serde_json::Value::String(stamp.to_owned()))
                }
                None => Ok(t),
            })
            .map_err(|e| error(&dir, io::ErrorKind::InvalidInput, &e.to_string()))?;
        self.ensure_inside_root(&dir)?;
        fs::create_dir_all(&dir).map_err(|source| ProjectError::Write {
            path: dir.clone(),
            source,
        })?;
        self.ensure_inside_root(&dir)?;
        let initial = new_idea_file(self.buffers.root());
        let start_num: usize = initial
            .strip_prefix("ideas/idea-")
            .and_then(|s| s.strip_suffix(".md"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let mut chosen: Option<String> = None;
        for offset in 0..10_000usize {
            let file = format!("{IDEAS_DIR}/idea-{:03}.md", start_num + offset);
            let full = self.buffers.root().join(&file);
            self.ensure_inside_root(&full)?;
            match OpenOptions::new().write(true).create_new(true).open(&full) {
                Ok(mut f) => {
                    f.write_all(text.as_bytes())
                        .and_then(|()| f.sync_all())
                        .map_err(|source| ProjectError::Write {
                            path: full.clone(),
                            source,
                        })?;
                    chosen = Some(file);
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => {
                    return Err(ProjectError::Write { path: full, source });
                }
            }
        }
        let file = chosen.ok_or_else(|| {
            error(
                &dir,
                io::ErrorKind::AlreadyExists,
                "アイデアメモの新しいファイル名を確保できませんでした",
            )
        })?;
        self.buffers
            .settings_written_mut()
            .insert(file.clone(), text.clone());
        // 前に同じ名前のメモが AI のものだった記録が残っていれば打ち消す（T4-29）。
        self.reset_stale_fields(&file);
        Ok((file, text))
    }

    /// アイデアメモを昇格する：昇格先（設定DBのエントリ、章の末尾のスタブのシーン）を作り、メモに
    /// `status: 採用` と `promoted_to` を書く（直したキーの行だけを差し替える）。`seen` はアプリが知っている
    /// メモの内容で、今の内容と違えば何も作らない。昇格先を作れないとき（使われているID、保存していない変更の
    /// ある章など）はエラーで、メモも変えない。
    pub fn promote_idea(
        &mut self,
        file: &str,
        seen: &str,
        promotion: &Promotion,
    ) -> Result<Promoted, ProjectError> {
        let path = self.buffers.root().join(file);
        if !is_idea_path(file) {
            return Err(error(
                &path,
                io::ErrorKind::InvalidInput,
                "アイデアメモ（ideas/*.md）のパスではありません",
            ));
        }
        let current = self.read_settings_file(&path)?;
        if current != seen {
            return Ok(Promoted::Conflict { text: current });
        }
        let target = promotion.promoted_to();
        let text = match set_field(&current, "status", &serde_json::Value::from(ADOPTED))
            .and_then(|t| set_field(&t, "promoted_to", &serde_json::Value::from(target.clone())))
        {
            Ok(text) => text,
            Err(e) => {
                return Ok(Promoted::Unsupported {
                    message: e.to_string(),
                });
            }
        };
        // メモに書けなければ（読み取り専用）、昇格先を作る前に拒否する。
        if fs::metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &path,
                io::ErrorKind::PermissionDenied,
                "メモが読み取り専用なので、昇格できません",
            ));
        }
        // 本文の改行は、作るファイルの改行（`\n`）にそろえる。
        let body = body_of(&current).replace("\r\n", "\n");
        let scene = match promotion {
            Promotion::Entry { type_id, id, name } => {
                // 伏線の型の定義が無ければ標準の定義を作る。ファイルはあるのに読めなければ（YAML の誤りなど）、
                // 人の書いた定義を上書きしないように拒否する。
                let type_file = self
                    .root()
                    .join(format!("bible/types/{FORESHADOW_TYPE}.yaml"));
                let defined = self
                    .buffers
                    .project()
                    .bible
                    .types
                    .iter()
                    .any(|t| t.id == *type_id);
                if type_id == FORESHADOW_TYPE && !defined && type_file.exists() {
                    return Err(error(
                        &type_file,
                        io::ErrorKind::InvalidData,
                        "伏線の型の定義を読めません。直してから昇格してください",
                    ));
                }
                let type_missing = type_id == FORESHADOW_TYPE && !defined;
                self.check_new_entry(type_id, id, name, type_missing)?;
                if type_missing {
                    let types = self.buffers.root().join("bible/types");
                    fs::create_dir_all(&types).map_err(|source| ProjectError::Write {
                        path: types,
                        source,
                    })?;
                    self.write_settings_file(
                        &format!("bible/types/{FORESHADOW_TYPE}.yaml"),
                        FORESHADOW_TYPE_TEXT,
                    )?;
                }
                self.create_entry_with_body(type_id, id, name, &body)?;
                None
            }
            Promotion::Scene {
                file: chapter,
                id,
                title,
                place,
                route,
            } => {
                // 書く位置とルート（プロット表示の未配置から挿入位置へ置いたとき。T4-36）。要約はメモの最初の行。
                let meta = StubMeta {
                    summary: Some(&body),
                    route: route.as_deref(),
                    ai_draft: false,
                };
                let (at, added) = self.checked_stub(chapter, id, title, &meta, place)?;
                let text = self.insert_scene(chapter, at, &added)?;
                Some(StoryWritten {
                    file: chapter.clone(),
                    text,
                })
            }
        };
        // 昇格先はもう作ったので、メモを書けなくてもエラーにはせず、作ったものを返す（アプリの画面とコアの
        // 内容を食い違わせない）。
        if let Err(e) = self.write_settings_file(file, &text) {
            return Ok(Promoted::MemoUnwritten {
                target,
                scene,
                message: e.to_string(),
            });
        }
        Ok(Promoted::Saved {
            text,
            target,
            scene,
        })
    }

    /// スタブのシーンを足せるかを確認し、題名（前後の空白を除いたもの）を返す。章は開いている本文のファイルで、
    /// 保存していない変更も、まだ取り込んでいない外部の変更も無いこと。シーンIDは形が正しく、使われていないこと。
    pub(super) fn check_new_scene(
        &self,
        file: &str,
        id: &str,
        title: &str,
    ) -> Result<String, ProjectError> {
        let path = self.buffers.root().join(file);
        let invalid = |message: &str| error(&path, io::ErrorKind::InvalidInput, message);
        self.check_clean_chapter(file)?;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(invalid("シーンIDは英数字と _ で書きます"));
        }
        if scn_lang::analyze(self.buffers.project())
            .scenes
            .iter()
            .any(|s| s.id == id)
        {
            return Err(invalid(&format!("シーンID {id} はもう使われています")));
        }
        let title = title.trim();
        if title.is_empty() || title.contains(['\n', '\r']) {
            return Err(invalid("題名が空か、改行を含んでいます"));
        }
        Ok(title.to_owned())
    }

    // ---- あらすじ（`plot/`。T4-36、D092） ----

    /// 作品のあらすじ（読み飛ばしたものの通知も）。
    pub fn synopses(&self) -> Synopses {
        read_synopses(self.buffers.root())
    }

    /// あらすじの本文を書く（T4-36）。`file` があれば、そのファイルの本文だけを差し替える（フロントマターは
    /// 1バイトも変えない）。`seen` は画面が読んだときの内容で、ディスクの内容と違えば書かずに今の内容を返す。
    /// `file` が無ければ、ルート `route`（`None` はルートの無い列）のあらすじを新しく作る（そのルートのあらすじが
    /// もうあれば拒否する）。今の出自が `ai` の本文を人が直したら `ai-edited` と記録する。
    pub fn write_synopsis(
        &mut self,
        file: Option<&str>,
        route: Option<&str>,
        seen: Option<&str>,
        body: &str,
    ) -> Result<SynopsisWritten, ProjectError> {
        self.write_synopsis_as(file, route, seen, body, None)
    }

    /// あらすじの本文を書く。`ai` が `Some((タスク, モデル))` なら AI が書いたものとして本文の出自を `ai` と記録し、
    /// `None` なら人が書いたものとして、今の出自が `ai` の本文を直したら `ai-edited` と記録する。
    pub(super) fn write_synopsis_as(
        &mut self,
        file: Option<&str>,
        route: Option<&str>,
        seen: Option<&str>,
        body: &str,
        ai: Option<(&str, &str)>,
    ) -> Result<SynopsisWritten, ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        let body = body.replace("\r\n", "\n");
        let Some(file) = file else {
            let route = route
                .map(|r| meta_value(r).map_err(|e| refused(format!("ルート：{e}"))))
                .transpose()?;
            if let Some(existing) = self.synopses().for_route(route.as_deref()) {
                return Err(refused(format!(
                    "このルートのあらすじは {} にあります",
                    existing.file
                )));
            }
            let dir = self.buffers.root().join(PLOT_DIR);
            fs::create_dir_all(&dir).map_err(|source| ProjectError::Write {
                path: dir.clone(),
                source,
            })?;
            let file = new_synopsis_file(self.buffers.root(), route.as_deref());
            let text = new_synopsis_text(route.as_deref(), &body);
            if let Some((task, model)) = ai {
                let prov_path = self.buffers.root().join(PROVENANCE_FILE);
                self.ensure_inside_root(&prov_path)?;
                if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                    return Err(error(
                        &prov_path,
                        io::ErrorKind::PermissionDenied,
                        "出自の記録（ai/provenance.jsonl）が読み取り専用のため保存できません",
                    ));
                }
                let prov = read_provenance(self.buffers.root())?;
                if !prov.problems.is_empty() {
                    return Err(error(
                        &prov_path,
                        io::ErrorKind::InvalidData,
                        "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に保存できません",
                    ));
                }
                self.write_settings_file(&file, &text)?;
                let at = provenance_now();
                let mut records = reset_field_records(&prov, &file, &at);
                records.push(Record {
                    file: Some(file.clone()),
                    key: Some(scn_lang::provenance::BODY_KEY.to_owned()),
                    origin: AI.to_owned(),
                    task: task.to_owned(),
                    model: model.to_owned(),
                    at,
                    ..Record::default()
                });
                if let Err(e) = append_provenance(self.buffers.root(), &records) {
                    let _ = fs::remove_file(self.buffers.root().join(&file));
                    self.buffers.settings_written_mut().remove(&file);
                    return Err(e);
                }
            } else {
                self.write_settings_file(&file, &text)?;
                // 前に同じ名前のあらすじが AI のものだった記録が残っていれば打ち消す。
                self.reset_stale_fields(&file);
            }
            let prior_provenance = ai.map(|_| PriorFieldProvenance {
                file: file.clone(),
                key: scn_lang::provenance::BODY_KEY.to_owned(),
                ..PriorFieldProvenance::default()
            });
            return Ok(SynopsisWritten::Saved {
                file,
                before: None,
                text,
                prior_provenance,
            });
        };
        if !is_plot_path(file) {
            return Err(refused(format!(
                "{file} はあらすじ（plot/*.md）のパスではありません"
            )));
        }
        let current = match read_disk(&self.buffers.root().join(file)) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Err(refused(format!("{file} はUTF-8で読めないので、書きません")));
            }
        };
        let Some(current) = current.filter(|c| Some(c.as_str()) == seen) else {
            return Ok(SynopsisWritten::Conflict {
                file: file.to_owned(),
                text: match read_disk(&self.buffers.root().join(file)) {
                    Disk::Text(text) => Some(text),
                    _ => None,
                },
            });
        };
        // フロントマターの無いあらすじに `---` で始まる本文を書くと、フロントマターと読み違えるので、空の
        // フロントマターを置く。
        let has_front = body_of(&current).len() != current.trim_start_matches('\u{feff}').len();
        let text = if !has_front && body.starts_with("---") {
            new_synopsis_text(None, &body)
        } else {
            set_body(&current, &body)
        };
        let (prior_provenance, prov_for_ai) = if let Some((task, model)) = ai {
            let prov_path = self.buffers.root().join(PROVENANCE_FILE);
            self.ensure_inside_root(&prov_path)?;
            if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::PermissionDenied,
                    "出自の記録（ai/provenance.jsonl）が読み取り専用のため保存できません",
                ));
            }
            let prov = read_provenance(self.buffers.root())?;
            if !prov.problems.is_empty() {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::InvalidData,
                    "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に保存できません",
                ));
            }
            let prior = prov
                .latest_fields()
                .get(&(file, scn_lang::provenance::BODY_KEY))
                .map(|rec| PriorFieldProvenance {
                    file: file.to_owned(),
                    key: scn_lang::provenance::BODY_KEY.to_owned(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                    value_hash: rec.value_hash.clone(),
                })
                .unwrap_or_else(|| PriorFieldProvenance {
                    file: file.to_owned(),
                    key: scn_lang::provenance::BODY_KEY.to_owned(),
                    ..PriorFieldProvenance::default()
                });
            (Some(prior), Some((task, model)))
        } else {
            (None, None)
        };
        self.write_settings_file(file, &text)?;
        if let Some((task, model)) = prov_for_ai {
            let record = Record {
                file: Some(file.to_owned()),
                key: Some(scn_lang::provenance::BODY_KEY.to_owned()),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: provenance_now(),
                ..Record::default()
            };
            if let Err(e) = append_provenance(self.buffers.root(), &[record]) {
                if let Err(rb_err) = write_source(self.buffers.root(), file, &current) {
                    return Err(refused(format!(
                        "出自の記録に失敗しました（{e}）。さらにあらすじの巻き戻しにも失敗しました：{rb_err}"
                    )));
                }
                self.buffers
                    .settings_written_mut()
                    .insert(file.to_owned(), current);
                return Err(e);
            }
        } else {
            self.record_edited_ai_fields(file, &current, &text);
        }
        Ok(SynopsisWritten::Saved {
            file: file.to_owned(),
            before: Some(current),
            text,
            prior_provenance,
        })
    }
}

/// 型定義の内容を、型 `type_id` の名前 `name` の新しい型としてコピーしたもの（T4-9）。名前を替えて `builtin` を除き
/// （[`retitle_type`]）、読み直して、名前が替わり、`builtin` が無く、元と同じ項目を読めることを確認する。
fn copied_type(source: &str, type_id: &str, name: &str) -> Result<String, ProjectError> {
    let unsupported = || {
        ProjectError::Refused(
            "この型は、名前か builtin の書き方のせいでコピーできません。ソース表示で内容をコピーしてください"
                .to_owned(),
        )
    };
    let Some(from) = parse_entry_type(type_id, source).0 else {
        return Err(ProjectError::Refused(
            "元の型の定義を YAML として読めません。直してからコピーしてください".to_owned(),
        ));
    };
    let text = retitle_type(source, name).map_err(|_| unsupported())?;
    match parse_entry_type(type_id, &text).0 {
        Some(to) if to.name == name && to.builtin.is_none() && to.fields == from.fields => Ok(text),
        _ => Err(unsupported()),
    }
}

/// 設定DBのエントリ（`bible/entries/<型>/<ID>.md`）または企画書（`concept.md`）の安全な相対パスか。
pub(super) fn is_entry_or_concept_path(file: &str) -> bool {
    let parts: Vec<&str> = file.split('/').collect();
    let safe = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.contains('\\');
    match parts.as_slice() {
        [CONCEPT_FILE] => true,
        ["bible", "entries", type_id, name] => safe(type_id) && safe(name) && name.ends_with(".md"),
        _ => false,
    }
}

pub(super) fn snapshot_plain_value(value: &serde_json::Value) -> Option<String> {
    let text = match value {
        serde_json::Value::Null => return None,
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(snapshot_plain_value)
            .collect::<Vec<_>>()
            .join("、"),
        other => other.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

/// 本文内に連続バッククォートが含まれていても壊れない Markdown コードフェンス文字列を返す。
pub(super) fn safe_markdown_fence(text: &str) -> String {
    let mut max_run = 0usize;
    let mut cur = 0usize;
    for ch in text.chars() {
        if ch == '`' {
            cur += 1;
            max_run = max_run.max(cur);
        } else {
            cur = 0;
        }
    }
    "`".repeat(max_run.max(2) + 1)
}
