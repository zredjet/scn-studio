//! 収録済みボイス音声ファイルの解決（T5-15、D101）。
//!
//! 優先順位：
//! 1. `assets/catalog.yaml` の `voices`（または `voice`）節に `<キャラID>_<行ID>` または `<行ID>` が明示登録されていればそれを使う
//! 2. 規約パス `assets/voice/<キャラID>_<行ID>.{wav,ogg,mp3,m4a,flac}`
//! 3. キャラ別サブフォルダ `assets/voice/<キャラID>/<キャラID>_<行ID>.{wav,ogg,mp3,m4a,flac}`
//!
//! すべてのパスは `assets/` 境界内・実在ファイル・シンボリックリンク脱出なしを検証し、
//! **シンボリックリンク解決後の実ファイル拡張子**も音声拡張子に限定する。
//! 一括解決（`VoiceIndex`）では `assets/voice/` を1回だけ走査し、大量の `canonicalize` を避ける。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::assets::{asset_file_in_root, catalog_files};
use crate::ir::{Ir, Op};

/// 収録済みボイスとして許可する音声拡張子（優先順）。
pub const VOICE_EXTENSIONS: [&str; 5] = ["wav", "ogg", "mp3", "m4a", "flac"];

/// パス成分として安全な単一セグメントか（`/`・`\`・`..`・制御文字を含まない）。
fn is_safe_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains(['/', '\\', '\0'])
        && !s.chars().any(char::is_control)
}

/// 音声ファイルとして許可された拡張子か。
pub fn is_voice_audio_path(path: &str) -> bool {
    let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    VOICE_EXTENSIONS.contains(&lower.as_str())
}

fn extension_rank(path: &Path) -> Option<usize> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    VOICE_EXTENSIONS.iter().position(|e| *e == ext)
}

fn canonical_audio_in_base(base: &Path, relative: &str) -> Option<String> {
    let rel = Path::new(relative);
    if relative.is_empty()
        || rel
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let canonical = fs::canonicalize(base.join(rel)).ok()?;
    if !canonical.starts_with(base) || !canonical.is_file() {
        return None;
    }
    let display = canonical.display().to_string();
    is_voice_audio_path(&display).then_some(display)
}

/// `assets/voice/` を 1 回だけ走査して構築する一括ボイス索引。
#[doc(hidden)]
pub struct VoiceIndex {
    assets_base: Option<PathBuf>,
    catalog_voices: BTreeMap<String, String>,
    /// `assets/voice/<stem>.<ext>` の最優先実在パス（key = stem）。
    flat: BTreeMap<String, (usize, String)>,
    /// `assets/voice/<speaker>/<stem>.<ext>` の最優先実在パス（key = (speaker, stem)）。
    nested: BTreeMap<(String, String), (usize, String)>,
}

impl VoiceIndex {
    #[doc(hidden)]
    pub fn build(root: &Path) -> Self {
        let catalog = catalog_files(root);
        let assets_base = (|| {
            let canon_root = fs::canonicalize(root).ok()?;
            let base = fs::canonicalize(root.join("assets")).ok()?;
            base.starts_with(&canon_root).then_some(base)
        })();
        let mut flat: BTreeMap<String, (usize, String)> = BTreeMap::new();
        let mut nested: BTreeMap<(String, String), (usize, String)> = BTreeMap::new();

        if let Some(base) = &assets_base {
            let voice_dir = base.join("voice");
            if let Ok(canon_voice) = fs::canonicalize(&voice_dir)
                && canon_voice.starts_with(base)
                && canon_voice.is_dir()
                && let Ok(entries) = fs::read_dir(&canon_voice)
            {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    if name.starts_with('.') {
                        continue;
                    }
                    let Ok(canon) = fs::canonicalize(&path) else {
                        continue;
                    };
                    if !canon.starts_with(base) {
                        continue;
                    }
                    if canon.is_file() {
                        if let Some(rank) = extension_rank(&canon)
                            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                        {
                            let abs = canon.display().to_string();
                            flat.entry(stem.to_owned())
                                .and_modify(|cur| {
                                    if rank < cur.0 {
                                        *cur = (rank, abs.clone());
                                    }
                                })
                                .or_insert((rank, abs));
                        }
                    } else if canon.is_dir()
                        && let Ok(sub_entries) = fs::read_dir(&canon)
                    {
                        for sub in sub_entries.flatten() {
                            let sub_path = sub.path();
                            let Ok(sub_canon) = fs::canonicalize(&sub_path) else {
                                continue;
                            };
                            if !sub_canon.starts_with(base) || !sub_canon.is_file() {
                                continue;
                            }
                            if let Some(rank) = extension_rank(&sub_canon)
                                && let Some(stem) = sub_path.file_stem().and_then(|s| s.to_str())
                            {
                                let abs = sub_canon.display().to_string();
                                nested
                                    .entry((name.clone(), stem.to_owned()))
                                    .and_modify(|cur| {
                                        if rank < cur.0 {
                                            *cur = (rank, abs.clone());
                                        }
                                    })
                                    .or_insert((rank, abs));
                            }
                        }
                    }
                }
            }
        }

        Self {
            assets_base,
            catalog_voices: catalog.voices,
            flat,
            nested,
        }
    }

    #[doc(hidden)]
    pub fn resolve(&self, speaker_id: &str, line_id: &str) -> Option<String> {
        let base = self.assets_base.as_ref()?;
        let bare_line = line_id.trim().strip_prefix('^').unwrap_or(line_id.trim());
        let speaker = speaker_id.trim();
        if !is_safe_segment(speaker) || !is_safe_segment(bare_line) {
            return None;
        }
        let key = format!("{speaker}_{bare_line}");

        // 1. カタログ明示登録（`<speaker>_<line_id>` → `<line_id>` の順）
        for lookup in [key.as_str(), bare_line] {
            if let Some(rel) = self.catalog_voices.get(lookup)
                && is_voice_audio_path(rel)
                && let Some(abs) = canonical_audio_in_base(base, rel)
            {
                return Some(abs);
            }
        }

        // 2. `assets/voice/<speaker>_<line_id>.<ext>`
        if let Some((_, abs)) = self.flat.get(&key) {
            return Some(abs.clone());
        }

        // 3. `assets/voice/<speaker>/<speaker>_<line_id>.<ext>`
        if let Some((_, abs)) = self.nested.get(&(speaker.to_owned(), key)) {
            return Some(abs.clone());
        }

        None
    }
}

/// 1 台詞（話者ID＋行ID）に対応するボイスファイルの絶対パスを解決する。
pub fn resolve_voice_in(
    root: &Path,
    catalog_voices: &BTreeMap<String, String>,
    speaker_id: &str,
    line_id: &str,
) -> Option<String> {
    let bare_line = line_id.trim().strip_prefix('^').unwrap_or(line_id.trim());
    let speaker = speaker_id.trim();
    if !is_safe_segment(speaker) || !is_safe_segment(bare_line) {
        return None;
    }
    let key = format!("{speaker}_{bare_line}");

    // 1. カタログ明示登録（`<speaker>_<line_id>` → `<line_id>` の順）
    for lookup in [key.as_str(), bare_line] {
        if let Some(rel) = catalog_voices.get(lookup)
            && is_voice_audio_path(rel)
            && let Some(abs) = asset_file_in_root(root, rel)
            && is_voice_audio_path(&abs)
        {
            return Some(abs);
        }
    }

    // 2. `assets/voice/<speaker>_<line_id>.<ext>`
    for ext in VOICE_EXTENSIONS {
        let rel = format!("voice/{key}.{ext}");
        if let Some(abs) = asset_file_in_root(root, &rel)
            && is_voice_audio_path(&abs)
        {
            return Some(abs);
        }
    }

    // 3. `assets/voice/<speaker>/<speaker>_<line_id>.<ext>`
    for ext in VOICE_EXTENSIONS {
        let rel = format!("voice/{speaker}/{key}.{ext}");
        if let Some(abs) = asset_file_in_root(root, &rel)
            && is_voice_audio_path(&abs)
        {
            return Some(abs);
        }
    }

    None
}

/// カタログを読み込んで単一の台詞のボイスファイルを解決する。
pub fn resolve_voice_file(root: &Path, speaker_id: &str, line_id: &str) -> Option<String> {
    let catalog = catalog_files(root);
    resolve_voice_in(root, &catalog.voices, speaker_id, line_id)
}

fn collect_say_keys(ops: &[Op], keys: &mut BTreeSet<(String, String)>) {
    for op in ops {
        match op {
            Op::Say {
                speaker,
                line_id: Some(line_id),
                ..
            } => {
                keys.insert((speaker.clone(), line_id.clone()));
            }
            Op::Choice { options, .. } => {
                for opt in options {
                    collect_say_keys(&opt.body, keys);
                }
            }
            Op::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    collect_translatable_say_keys(&branch.body, keys);
                }
                if let Some(body) = else_body {
                    collect_translatable_say_keys(body, keys);
                }
            }
            _ => {}
        }
    }
}

fn collect_translatable_say_keys(ops: &[Op], keys: &mut BTreeSet<(String, String)>) {
    collect_say_keys(ops, keys);
}

/// IR 全体の台詞（`Op::Say`）に対応する収録済みボイスのマップ（`"<speaker>_<line_id>" -> 絶対パス`）を構築する。
pub fn collect_voices_for_ir(root: &Path, ir: &Ir) -> BTreeMap<String, String> {
    let mut keys = BTreeSet::new();
    for scene in &ir.scenes {
        collect_say_keys(&scene.ops, &mut keys);
    }
    if keys.is_empty() {
        return BTreeMap::new();
    }
    let index = VoiceIndex::build(root);
    let mut out = BTreeMap::new();
    for (speaker, line_id) in keys {
        if let Some(abs) = index.resolve(&speaker, &line_id) {
            out.insert(format!("{speaker}_{line_id}"), abs);
        }
    }
    out
}
