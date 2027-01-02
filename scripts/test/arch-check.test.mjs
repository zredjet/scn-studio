// scripts/arch-check.mjs・scripts/gen-arch-map.mjs・scripts/lib/lex.mjs の自己テスト（T8-02 / D107）。
// Wave 1 /tri-review で発見された全バイパス・誤消去・誤分類に対する回帰テストを含む。

import assert from "node:assert/strict";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import {
  checkRatchetNoIncrease,
  matchGlob,
  parseRatchetToml,
  runArchCheck,
} from "../arch-check.mjs";
import {
  DEFAULT_ROOT,
  extractTauriCommands,
  generateArchMap,
  parseCargoDependencies,
} from "../gen-arch-map.mjs";
import { maskRust, maskTs, stripCfgTestItems } from "../lib/lex.mjs";

function makeTempRepo() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "scn-arch-test-"));
  mkdirSync(path.join(dir, "app/src/core"), { recursive: true });
  mkdirSync(path.join(dir, "app/src-tauri/src"), { recursive: true });
  mkdirSync(path.join(dir, "crates/scn-workspace/src/workspace"), {
    recursive: true,
  });
  mkdirSync(path.join(dir, "docs/generated"), { recursive: true });
  mkdirSync(path.join(dir, "scripts"), { recursive: true });

  writeFileSync(
    path.join(dir, "Cargo.toml"),
    '[workspace]\nmembers = ["crates/scn-workspace", "app/src-tauri"]\n',
  );
  writeFileSync(
    path.join(dir, "crates/scn-workspace/Cargo.toml"),
    '[package]\nname = "scn-workspace"\n[dependencies]\n',
  );
  writeFileSync(
    path.join(dir, "app/src-tauri/Cargo.toml"),
    '[package]\nname = "scn-app"\n[dependencies]\nscn-workspace = { path = "../../crates/scn-workspace" }\n',
  );
  writeFileSync(
    path.join(dir, "crates/scn-workspace/src/workspace/mod.rs"),
    "pub struct Workspace;\nimpl Workspace {\n    pub fn open() {}\n}\nmod story;\n",
  );
  writeFileSync(
    path.join(dir, "crates/scn-workspace/src/workspace/story.rs"),
    "impl super::Workspace {}\n",
  );
  writeFileSync(
    path.join(dir, "app/src-tauri/src/state.rs"),
    "pub(crate) struct AppState {\n    pub(crate) watcher: Mutex<Option<()>>,\n}\n",
  );
  writeFileSync(
    path.join(dir, "app/src-tauri/src/story.rs"),
    "#[tauri::command]\npub fn hello() -> Result<String, String> {\n    Ok(String::new())\n}\n",
  );
  writeFileSync(
    path.join(dir, "app/src/core/api.ts"),
    'import { invoke } from "@tauri-apps/api/core";\nexport const hello = () => invoke("hello");\n',
  );
  writeFileSync(
    path.join(dir, "scripts/check-map.json"),
    JSON.stringify(
      {
        version: 1,
        full_fallback_patterns: ["Cargo.toml"],
        rules: [
          {
            id: "docs-spec",
            match: ["docs/spec/spec.md"],
            rust_crates: ["scn-workspace"],
            frontend_pkgs: [],
          },
        ],
      },
      null,
      2,
    ),
  );
  writeFileSync(
    path.join(dir, "arch-ratchet.toml"),
    `[limits]
raw_invoke_outside_api = 0
workspace_to_ai_refs = 0
workspace_pub_methods = 1
tauri_direct_state_locks = 0
tauri_appstate_raw_mutexes = 1
tauri_raw_json_macros = 0
tauri_raw_response_commands = 0
check_map_uncovered_cross_refs = 0
arch_map_stale = 0
unauthorized_lang_internal_refs = 0
`,
  );
  writeFileSync(
    path.join(dir, "docs/generated/arch-map.md"),
    generateArchMap(dir),
  );
  return dir;
}

test("実リポジトリが構造ラチェットゲートに合格する", () => {
  const res = runArchCheck(DEFAULT_ROOT);
  assert.equal(res.ok, true, `違反あり: ${res.errors.join("; ")}`);
});

test("matchGlob が ** と * と Windows 区切りを正しく判定する", () => {
  assert.equal(matchGlob("app/src/**", "app/src/ai/AiScreen.tsx"), true);
  assert.equal(matchGlob("**/tsconfig.json", "app/tsconfig.json"), true);
  assert.equal(matchGlob("**/tsconfig.json", "tsconfig.json"), true);
  assert.equal(
    matchGlob(
      "crates/*/tests/fixtures/**",
      "crates\\scn-lang\\tests\\fixtures\\a.scn",
    ),
    true,
  );
  assert.equal(
    matchGlob("crates/scn-ai/src/*.rs", "crates/scn-ai/src/sub/run.rs"),
    false,
  );
});

test("parseRatchetToml と上限引き上げ禁止検査", () => {
  const base = parseRatchetToml("[limits]\na = 0\nb = 42\n");
  const raised = parseRatchetToml("[limits]\na = 0\nb = 43\n");
  assert.deepEqual(base, { a: 0, b: 42 });
  assert.equal(checkRatchetNoIncrease(base, base).length, 0);
  assert.ok(checkRatchetNoIncrease(raised, base).some((e) => e.includes("b")));
});

test("1パス字句スキャナが文字列・raw文字列・文字リテラル・JSX内 /* を破壊しない（回帰）", () => {
  // Rust: "http://..." の後続 json! を残し、r#"json!(0)"# は無視する。
  const rustSrc = `
fn demo() {
    let _ = ("http://example.com", serde_json::json!(1));
    let _ = r#"json!(0)"#;
    let _ = '}';
    let _ = "ideas/*.md"; /* nested /* comment */ end */
}
`;
  const masked = maskRust(rustSrc, { maskStrings: true });
  assert.equal([...masked.matchAll(/\bjson!\s*\(/g)].length, 1);
  assert.ok(masked.includes("serde_json::json!(1)"));

  // TS/TSX: ExportScreen.tsx / AiScreen.tsx の実データに含まれる `data/*/scn/` と `ai/*.yaml` で後続コードが消えない。
  for (const rel of [
    "app/src/export/ExportScreen.tsx",
    "app/src/ai/AiScreen.tsx",
    "app/src/export/tiles.ts",
  ]) {
    const raw = readFileSync(path.join(DEFAULT_ROOT, rel), "utf8");
    const out = maskTs(raw, {
      maskStrings: false,
      isTsx: rel.endsWith(".tsx"),
    });
    assert.equal(out.split("\n").length, raw.split("\n").length);
    // 末尾側の export / return が丸ごと消えていないことを確認する。
    assert.ok(out.slice(-400).trim().length > 0, `${rel} 末尾が消失しました`);
  }
});

test("stripCfgTestItems がファイル途中の #[cfg(test)] のみ除き後続の本番コードを保持する（回帰）", () => {
  const src = `
mod feature {
    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    mod tests {
        fn helper() { let _ = json!(0); }
    }

    fn production() {
        let _ = json!(1);
    }
}
`;
  const cleaned = stripCfgTestItems(src, { maskStrings: true });
  assert.equal([...cleaned.matchAll(/\bjson!\s*\(/g)].length, 1);
  assert.ok(cleaned.includes("fn production()"));
});

test("parseCargoDependencies が [dependencies.foo]・[target.*.dependencies]・package 別名リネームを検出する（回帰）", () => {
  const toml = `
[dependencies]
serde = "1"
rt = { package = "tokio", version = "1" }
[dependencies.scn-lsp]
path = "../../crates/scn-lsp"
[target.'cfg(windows)'.dependencies]
reqwest = "0.13"
[dev-dependencies]
minijinja = "2"
`;
  const parsed = parseCargoDependencies(toml);
  assert.deepEqual(parsed.workspaceDeps, ["scn-lsp"]);
  assert.deepEqual(parsed.heavyDeps, ["reqwest", "tokio"]);
});

test("extractTauriCommands が #[tauri::command(async)]・タプル引数・コメントアウトガードを正確に扱う（回帰）", () => {
  const dir = makeTempRepo();
  try {
    writeFileSync(
      path.join(dir, "app/src-tauri/src/story.rs"),
      `
#[
    tauri::command(async)
]
pub fn tuple_cmd<R: tauri::Runtime>(
    expected_session_id: u64,
    span: (usize, usize),
) -> Result<Response, String> {
    // refuse_during_auto(&state, &root, &file)?;
    let _ = acquire_batch_guard(&state)?;
    Ok(Response::new(vec![]))
}
`,
    );
    const cmds = extractTauriCommands(dir);
    assert.equal(cmds.length, 1);
    assert.equal(cmds[0].name, "tuple_cmd");
    assert.equal(cmds[0].asyncKind, "pool");
    assert.equal(cmds[0].hasSessionParam, true);
    assert.equal(cmds[0].hasAutoGuard, true);
    assert.equal(cmds[0].hasBatchGuard, true);
    assert.equal(cmds[0].returnsResponse, true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("構造ゲートの全バイパス形（use crate::ai;・修飾impl・別名ロック・動的import・上限引上げ）を拒否する", () => {
  const dir = makeTempRepo();
  try {
    assert.equal(runArchCheck(dir).ok, true);

    // 1a. import type は許可しつつ、動的 import("@tauri-apps/api/core") は拒否する。
    writeFileSync(
      path.join(dir, "app/src/ok_type.ts"),
      'import type { InvokeArgs } from "@tauri-apps/api/core";\nexport type X = InvokeArgs;\n',
    );
    assert.equal(runArchCheck(dir).ok, true);
    rmSync(path.join(dir, "app/src/ok_type.ts"));

    writeFileSync(
      path.join(dir, "app/src/bad_dyn.ts"),
      'export const f = async () => (await import("@tauri-apps/api/core")).invoke<Record<string, unknown>>("x");\n',
    );
    let res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(res.errors.some((e) => e.includes("raw_invoke_outside_api")));
    rmSync(path.join(dir, "app/src/bad_dyn.ts"));

    // 1b. 常時ゼロ不変条件の上限を 1 へ書き換えても拒否される。
    const origRatchet = readFileSync(
      path.join(dir, "arch-ratchet.toml"),
      "utf8",
    );
    writeFileSync(
      path.join(dir, "arch-ratchet.toml"),
      origRatchet.replace(
        "raw_invoke_outside_api = 0",
        "raw_invoke_outside_api = 1",
      ),
    );
    res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(res.errors.some((e) => e.includes("常時ゼロ不変条件")));
    writeFileSync(path.join(dir, "arch-ratchet.toml"), origRatchet);

    // 2. `use crate::ai;` による workspace_to_ai_refs バイパスを検出する。
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/mod.rs"),
      "use crate::ai;\npub struct Workspace;\nimpl Workspace {\n    pub fn open() { let _ = ai::x(); }\n}\n",
    );
    res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(res.errors.some((e) => e.includes("workspace_to_ai_refs")));

    // 3. 修飾パス impl + #[inline] pub const fn によるメソッド数回避を検出する。
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/mod.rs"),
      "pub struct Workspace;\nimpl crate::workspace::Workspace {\n    pub fn open() { let _ = '}'; }\n    #[inline] pub const fn extra() {}\n}\n",
    );
    res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(res.errors.some((e) => e.includes("workspace_pub_methods")));

    // 3b. workspace 子モジュールの pub(super) は非公開相当で除外しつつ、workspace/mod.rs の pub(super) や
    // 外部 #[path] マウント・型別名 impl Ws・where 句 impl によるバイパスはすべて計上する（T8-14・Wave 4 回帰）。
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/mod.rs"),
      "pub struct Workspace;\nimpl Workspace {\n    pub fn open() {}\n}\nmod story;\n",
    );
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/story.rs"),
      "impl Workspace {\n    pub(super) fn internal_helper() {}\n}\n",
    );
    res = runArchCheck(dir);
    assert.equal(
      res.ok,
      true,
      "子モジュールの pub(super) は mod 内部限定のため計上しない",
    );

    // 3c. workspace/mod.rs の pub(super) は crate 公開のため計上する。
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/mod.rs"),
      "pub struct Workspace;\nimpl Workspace {\n    pub fn open() {}\n    pub(super) fn leak_to_crate() {}\n}\nmod story;\n",
    );
    res = runArchCheck(dir);
    assert.equal(
      res.ok,
      false,
      "workspace/mod.rs の pub(super) はクレート内公開のため計上する",
    );
    assert.ok(res.errors.some((e) => e.includes("workspace_pub_methods")));

    // 3d. lib.rs から `#[path = "workspace/probe.rs"]` でマウントした pub(super) は crate 公開のため計上する。
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/mod.rs"),
      "pub struct Workspace;\nimpl Workspace {\n    pub fn open() {}\n}\nmod story;\n",
    );
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/lib.rs"),
      '#[path = "workspace/probe.rs"]\nmod probe;\n',
    );
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/probe.rs"),
      "impl crate::workspace::Workspace {\n    pub(super) fn leaked_via_path() {}\n}\n",
    );
    res = runArchCheck(dir);
    assert.equal(
      res.ok,
      false,
      "外部 #[path] マウントされた workspace/probe.rs の pub(super) を計上すること",
    );
    assert.ok(res.errors.some((e) => e.includes("workspace_pub_methods")));
    rmSync(path.join(dir, "crates/scn-workspace/src/lib.rs"));
    rmSync(path.join(dir, "crates/scn-workspace/src/workspace/probe.rs"));

    // 3e. `use ... Workspace as Ws;` 別名と `where` 句付き impl も捕捉する。
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/story.rs"),
      "use crate::workspace::Workspace as Ws;\nimpl Ws where (): Sized {\n    pub fn sneak_alias() {}\n}\n",
    );
    res = runArchCheck(dir);
    assert.equal(
      res.ok,
      false,
      "型別名＋where 句 impl の pub fn を計上すること",
    );
    assert.ok(res.errors.some((e) => e.includes("workspace_pub_methods")));
    writeFileSync(
      path.join(dir, "crates/scn-workspace/src/workspace/story.rs"),
      "impl super::Workspace {}\n",
    );

    // 3f. 許可外クレート（scn-lsp / scn-app）からの scn_lang::internal 直接参照を拒否する（T8-12・Wave 4 回帰）。
    mkdirSync(path.join(dir, "crates/scn-lsp/src"), { recursive: true });
    writeFileSync(
      path.join(dir, "crates/scn-lsp/src/lib.rs"),
      "use scn_lang::internal::without_bom;\n",
    );
    res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(
      res.errors.some((e) => e.includes("unauthorized_lang_internal_refs")),
    );
    rmSync(path.join(dir, "crates/scn-lsp/src/lib.rs"));

    // 4. 変数名別名 locked(&s.workspace)・改行 .lock()・json!{ }・std::sync::Mutex< を検出する。
    writeFileSync(
      path.join(dir, "app/src-tauri/src/state.rs"),
      "pub(crate) struct AppState {\n    pub(crate) watcher: std::sync::Mutex<Option<()>>,\n    pub(crate) extra: std::sync::RwLock<()>,\n}\n",
    );
    writeFileSync(
      path.join(dir, "app/src-tauri/src/story.rs"),
      `#[tauri::command]
pub fn bad_lock(s: State<'_, AppState>) -> Result<Response, String> {
    let _g = locked(&s.workspace)?;
    let _m = s.watcher
        .lock();
    let _v = json!{ "a": 1 };
    Ok(Response::new(vec![]))
}
`,
    );
    writeFileSync(
      path.join(dir, "docs/generated/arch-map.md"),
      generateArchMap(dir),
    );
    res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(res.errors.some((e) => e.includes("tauri_direct_state_locks")));
    assert.ok(res.errors.some((e) => e.includes("tauri_appstate_raw_mutexes")));
    assert.ok(res.errors.some((e) => e.includes("tauri_raw_json_macros")));
    assert.ok(
      res.errors.some((e) => e.includes("tauri_raw_response_commands")),
    );

    // 5. CARGO_MANIFEST_DIR + .join("../...") と include_str!(r#"..."#) の未網羅参照を検出する。
    writeFileSync(
      path.join(dir, "app/src-tauri/src/state.rs"),
      "pub(crate) struct AppState {\n    pub(crate) watcher: Mutex<Option<()>>,\n}\n",
    );
    writeFileSync(
      path.join(dir, "app/src-tauri/src/story.rs"),
      `#[tauri::command]
pub fn hello() -> Result<String, String> {
    let _ = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/untracked/x.md");
    Ok(String::new())
}
`,
    );
    writeFileSync(
      path.join(dir, "docs/generated/arch-map.md"),
      generateArchMap(dir),
    );
    res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(
      res.errors.some((e) => e.includes("check_map_uncovered_cross_refs")),
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("route__*.snap ルールが欠けると check_map_uncovered_cross_refs が失敗する（回帰）", () => {
  const dir = makeTempRepo();
  try {
    mkdirSync(path.join(dir, "app/test"), { recursive: true });
    writeFileSync(
      path.join(dir, "app/test/route.test.ts"),
      `import { readFileSync } from "node:fs";
function snap(name: string) {
  return readFileSync(new URL(\`../../crates/scn-lang/tests/snapshots/\${name}.snap\`, import.meta.url), "utf8");
}
snap("route__houkago");
`,
    );
    writeFileSync(
      path.join(dir, "scripts/check-map.json"),
      JSON.stringify({
        version: 1,
        full_fallback_patterns: [],
        rules: [
          {
            id: "preview-only",
            match: ["crates/scn-lang/tests/snapshots/preview__*.snap"],
            rust_crates: ["scn-lang"],
            frontend_pkgs: ["app"],
          },
        ],
      }),
    );
    const res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(res.errors.some((e) => e.includes("route__sample.snap")));

    // バッククォートテンプレートリテラルのみの接頭辞も検出する（Wave 4 回帰）。
    writeFileSync(
      path.join(dir, "app/test/route.test.ts"),
      `import { readFileSync } from "node:fs";
function snap(name: string) {
  return readFileSync(new URL(\`../../crates/scn-lang/tests/snapshots/\${name}.snap\`, import.meta.url), "utf8");
}
const kind = "houkago";
snap(\`route__\${kind}\`);
`,
    );
    const resTpl = runArchCheck(dir);
    assert.equal(resTpl.ok, false);
    assert.ok(resTpl.errors.some((e) => e.includes("route__sample.snap")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("#[path = ...]・repo_root().join(...) の未網羅参照と不正 --base-ratchet を拒否する（Wave 4 回帰）", () => {
  const dir = makeTempRepo();
  try {
    // 1. #[path = "../../scn-lang/tests/support/mod.rs"] の未網羅を検出する。
    mkdirSync(path.join(dir, "crates/scn-ext/tests"), { recursive: true });
    writeFileSync(
      path.join(dir, "crates/scn-ext/tests/integration.rs"),
      '#[path = "../../scn-lang/tests/support/mod.rs"]\nmod support;\n',
    );
    let res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(
      res.errors.some((e) => e.includes("scn-lang/tests/support/mod.rs")),
    );
    rmSync(path.join(dir, "crates/scn-ext/tests/integration.rs"));

    // 2. CARGO_MANIFEST_DIR -> join("../..") ヘルパ経由の .join("crates/scn-lang/tests/fixtures") 未網羅を検出する。
    mkdirSync(path.join(dir, "crates/scn-cli/tests"), { recursive: true });
    writeFileSync(
      path.join(dir, "crates/scn-cli/tests/cli.rs"),
      `fn repo_root() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..") }
fn fixtures() -> PathBuf { repo_root().join("crates/scn-lang/tests/fixtures") }
`,
    );
    res = runArchCheck(dir);
    assert.equal(res.ok, false);
    assert.ok(
      res.errors.some((e) => e.includes("crates/scn-lang/tests/fixtures")),
    );
    rmSync(path.join(dir, "crates/scn-cli/tests/cli.rs"));

    // 3. 存在しない --base-ratchet 参照は黙ってスキップせずエラーにする。
    res = runArchCheck(DEFAULT_ROOT, {
      baseRatchetRef: "refs/heads/nonexistent-base-ratchet-probe",
    });
    assert.equal(res.ok, false);
    assert.ok(res.errors.some((e) => e.includes("--base-ratchet")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
