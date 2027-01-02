//! 開発用CLI `scn`（D012）。
//!
//! - `scn parse <file.scn> [--json]`：1つのファイルを解析し、診断を出す。ファイルがプロジェクトの中
//!   （上のディレクトリに `project.toml` がある）なら、プロジェクト全体で意味解析を行い、
//!   設定ファイルの診断（E801〜W804）と、そのファイルの診断を出す（ほかの章の診断は出さない）。
//!   プロジェクトの外なら、構文解析だけを行う。
//! - `scn ir <project-dir> [--compact]`：プロジェクト全体のIRを、標準出力にJSONで出す（`--compact` は整形しない）。
//! - `scn check [project-dir] [--stage 2] [--json]`：プロジェクト全体を検証し（読み込み・構文解析・意味解析の診断と、
//!   検証の段階1。D043。`--stage 2` で自動巡回も。D063）、診断を `ファイル:行:列 コード メッセージ ^行ID` の形で出す。
//! - `scn graph [project-dir] [--level scene|chapter|route] [--json]`：シーン、辺、条件、変数の読み書きを、
//!   粒度ごとに一覧で出す（D044）。
//! - `scn new <dir> [--title 作品名]`：新しい作品フォルダを作る（D044）。
//! - `scn format-doc [project-dir] [--check]`：`FORMAT.md` と `SCN.md`（コマンドの使い方。T4-8、D082）を、今の
//!   ツールのバージョンで書き直す（D044）。
//! - `scn export script [project-dir] [--format csv|xlsx] [--baseline] [-o file]`：台本を CSV か Excel 形式で
//!   書き出す（D051、D061）。収録の基準（`export/script-baseline.json`）があれば、変わった台詞を再収録候補にする。
//! - `scn export renpy [project-dir] [-o dir]`：Ren'Py のスクリプトを書き出す（D053）。
//! - `scn export tyrano [project-dir] [-o dir]`：ティラノスクリプトのシナリオを書き出す（D072）。
//! - `scn export utage [project-dir] [-o dir]`：宴のシナリオと設定のシート（Excel 形式）を書き出す（D073）。
//! - `scn export epub|pdf [project-dir] [--route 名前 | --ending ID] [--horizontal] [--no-notes] [-o file]`：
//!   経路ごとの EPUB と、縦書きPDFを組むための印刷用の HTML を書き出す（D074）。
//! - `scn export pdf … --typeset`：印刷用の HTML を書いた後に、`export/book.yaml` の `pdf_command` で PDF を組む
//!   （D075）。
//! - `scn export <プロファイル名> [project-dir] [-o 書き出し先] [--no-ai-drafts]`：作品フォルダの出力プロファイル
//!   `export/<名前>.yaml` のプラグイン（テンプレートか外部コマンド）で書き出す（D075）。
//! - `scn export orders [project-dir] [-o file]`：発注リストを CSV で書き出す（D054）。
//! - `scn export text [project-dir] [--route 名前 | --ending ID] [--no-notes] [-o file]`：ルート単位の通読用の
//!   テキストを書き出す（D056）。
//! - `scn lsp`：言語サーバー（LSP）を標準入出力で動かす（D076。VS Code 拡張などから使う）。
//! - `scn fmt <project-dir> [--check] [--json]`：行IDの無い行に行IDを付ける（仕様書9節、D041）。
//!   付けた行IDを `ファイル:行:列 ^ID` の形で出す。`--check` では書き換えず、付ける行があれば1で終わる。
//!   `project.toml` の `format_version` か `[dialogue]` を読めなければ、台詞の括弧を書かれたとおりに読めないので、
//!   何もせずに2で終わる（D045）。
//!
//! 終了コードは、成功が0、エラー（E）の診断があれば1、使い方の誤り・`project.toml` の無いフォルダ・
//! 入出力の誤りは2。`fmt` は本文の診断では1にしない（`--check` で行IDの無い行があるときだけ1）。
//!
//! 入れ子の深い本文でもスタックがあふれないよう、コマンドは大きなスタックのスレッドで実行する
//! （Windowsのメインスレッドは1MB。アプリと同じ64MB）。

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;

use clap::{Parser, Subcommand};
use scn_lang::ir::IrDiagnostic;
use scn_lang::{ProjectError, Severity};

mod ai_cmd;
mod export_cmd;
mod parse_cmd;
mod project_cmd;

use ai_cmd::{AiContextArgs, run_ai_context, run_mcp, run_provenance, run_provenance_record};
use export_cmd::{
    ScriptFormatArg, run_export_book, run_export_orders, run_export_plugin, run_export_renpy,
    run_export_script, run_export_text, run_export_tyrano, run_export_utage,
};
use parse_cmd::{GraphLevel, run_check, run_fmt, run_graph, run_ir, run_parse};
use project_cmd::{run_format_doc, run_lsp, run_new};

#[derive(Parser)]
#[command(
    name = "scn",
    version,
    about = "scn-studio のコマンド：作品フォルダの .scn と設定を解析・検証し、行IDを付け、書き出す",
    after_help = "使い方の説明：作品フォルダの SCN.md（scn-studio のリポジトリでは docs/guide/scn.md）。\n\
                  コマンドごとの説明は scn <コマンド> --help。"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 1つの .scn ファイルを解析し、診断を `ファイル:行:列 コード メッセージ` の形で出す
    Parse {
        /// 解析する .scn ファイル
        file: PathBuf,
        /// 診断をJSONで出す
        #[arg(long)]
        json: bool,
    },
    /// プロジェクト全体のIRを、標準出力にJSONで出す
    Ir {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）
        project: PathBuf,
        /// 整形しない（字下げと改行の無い）JSONで出す。入れ子の深い本文でも大きくならない
        #[arg(long)]
        compact: bool,
    },
    /// プロジェクト全体を検証し、診断を `ファイル:行:列 コード メッセージ ^行ID` の形で出す
    Check {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 検証の段階。2 なら自動巡回（条件を実行して、選べない選択肢や着かないシーンを調べる）と表記の検査も行い、
        /// エンディングごとの到達条件を標準エラーに出す（`--json` では `playthrough` に）
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=2))]
        stage: u8,
        /// 診断をJSONで出す
        #[arg(long)]
        json: bool,
    },
    /// シーン、辺、条件、変数の読み書きを、粒度ごとに一覧で出す
    Graph {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// まとめる粒度
        #[arg(long, value_enum, default_value_t = GraphLevel::Scene)]
        level: GraphLevel,
        /// JSONで出す
        #[arg(long)]
        json: bool,
    },
    /// 新しい作品フォルダを作る（無いフォルダか、空のフォルダに）
    New {
        /// 作るフォルダ
        dir: PathBuf,
        /// 作品名。省くとフォルダ名
        #[arg(long)]
        title: Option<String>,
    },
    /// FORMAT.md（形式の仕様と作品フォルダの規約）と SCN.md（コマンドの使い方）を、今のツールのバージョンで書き直す
    FormatDoc {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 書き直さずに、古いか（無いか）だけを確認する。どちらかが古ければ終了コード1
        #[arg(long)]
        check: bool,
    },
    /// AIタスクの補助（LLM は呼ばない）
    Ai {
        #[command(subcommand)]
        what: AiCommand,
    },
    /// 言語サーバー（LSP）を標準入出力で動かす（VS Code 拡張などのエディタから使う。診断、補完、定義へ移動、
    /// 参照、名前の変更、ホバー）
    Lsp,
    /// 作品専用の MCP サーバーを標準入出力（stdio JSON-RPC 2.0）で動かす（外部 AI エージェントから
    /// 検証・逆引き・影響スキャン・設定DB安全更新・行ID付与・出自記録を呼ぶ。T5-16、D101）
    Mcp {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 読み取り専用モード（設定DB更新・行ID付与・出自記録ツールを無効にする）
        #[arg(long)]
        read_only: bool,
    },
    /// 書き出す（台本など）
    #[command(
        after_help = "ほかの名前は、作品フォルダの出力プロファイル export/<名前>.yaml のプラグイン（template か \
                      command を書いたもの）で書き出します：scn export <名前> [project-dir] [-o 書き出し先] \
                      [--no-ai-drafts]"
    )]
    Export {
        #[command(subcommand)]
        what: ExportCommand,
    },
    /// 行IDの無い行に行IDを付け、付けた行IDを `ファイル:行:列 ^ID` の形で出す。整形はしない
    Fmt {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）
        project: PathBuf,
        /// 書き換えずに、行IDの無い行を出す。あれば終了コード1
        #[arg(long)]
        check: bool,
        /// JSONで出す
        #[arg(long)]
        json: bool,
        /// 付けた行IDを、AIが書いた行として出自の記録（ai/provenance.jsonl）に書き足す。値はタスクの名前
        /// （外部のエージェントなら external:claude-code など）
        #[arg(long, value_name = "TASK", requires = "model")]
        provenance: Option<String>,
        /// 出自の記録に書くモデルの名前（--provenance と一緒に）
        #[arg(long, requires = "provenance")]
        model: Option<String>,
    },
    /// AIが書いた行（出自の記録で ai か ai-edited の行）の一覧を出す。`--record` で設定DB・企画書等の項目出自も追記できる
    Provenance {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// JSONで出す
        #[arg(long)]
        json: bool,
        /// 一覧を CSV（UTF-8 の BOM 付き、CRLF）で書き出す先。`-` なら標準出力
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// 項目出自を記録するファイル（concept.md、bible/entries/<型>/<ID>.md、ideas/*.md、plot/*.md。T5-16）
        #[arg(long, value_name = "FILE", conflicts_with = "output")]
        record: Option<String>,
        /// `--record` で出自を記録する項目キー（複数指定可。本文は `#body`）
        #[arg(long, value_name = "KEY", requires = "record")]
        key: Vec<String>,
        /// `--record` で記録する出自の種類（ai / ai-edited / human）
        #[arg(long, default_value = "ai", requires = "record")]
        origin: String,
        /// `--record` で記録するタスク名（外部エージェントは `external:<名前>`）
        #[arg(long, requires = "record")]
        task: Option<String>,
        /// `--record` で記録するモデル名
        #[arg(long, requires = "record")]
        model: Option<String>,
    },
}

#[derive(Subcommand)]
enum AiCommand {
    /// タスクの定義から組み立てた文脈（LLM に渡す指示と依頼）を出す。LLM は呼ばない
    Context {
        /// タスクの名前（`ai/<名前>.yaml` の名前）
        task: String,
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 今のシーンのID（文脈に scene・previous_summaries を入れるタスクで）
        #[arg(long)]
        scene: Option<String>,
        /// コンテキスト長（トークン数）。省くと、タスクの接続先の context_tokens
        #[arg(long)]
        tokens: Option<u64>,
        /// 出力トークンの上限（トークン数）。省くと、タスクの接続先の output_tokens（無ければコンテキスト長の4分の1、多くて
        /// 4096）
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        output_tokens: Option<u64>,
        /// 対象のルート（ルートの骨格を作るタスクで。依頼に書き足す）
        #[arg(long)]
        route: Option<String>,
        /// 対象の設定DBエントリのパス（例：bible/entries/character/akari.md。キャラ深掘りAI・設定の下書きで）
        #[arg(long)]
        entry: Option<String>,
        /// 掛け合い相手の設定DBエントリのパス（試し掛け合いのタスクで）
        #[arg(long)]
        partner: Option<String>,
        /// 変更内容または方針転換の指示（一括見直し・影響範囲スキャンのタスクで）
        #[arg(long)]
        change: Option<String>,
        /// 指摘・診断の内容（`finding_fix_scene` で使用）
        #[arg(long)]
        message: Option<String>,
        /// 対象の行ID（`finding_fix_scene` で使用。例：k3fg）
        #[arg(long)]
        line: Option<String>,
        /// 診断コード（`finding_fix_scene` で使用。例：W203・I204・W506）
        #[arg(long)]
        code: Option<String>,
        /// 指摘・診断の発生元（`finding_fix_scene` で使用。省くと cli）
        #[arg(long)]
        source: Option<String>,
        /// 指定した 1 行（`--line`）のみに差分範囲を限定する（`finding_fix_scene` で使用）
        #[arg(long)]
        strict_line_scope: bool,
        /// 多言語翻訳の対象言語コード（`translate_scene` で必須。例：`en`・`zh-CN`）
        #[arg(long)]
        lang: Option<String>,
        /// 既存メモがある行も含めて収録演技メモの対象にする（`acting_notes` で使用）
        #[arg(long)]
        include_commented: bool,
        /// JSONで出す
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ExportCommand {
    /// 台本（収録と校正の表）を CSV（UTF-8 の BOM 付き、CRLF）か Excel 形式で書き出す
    Script {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 形式
        #[arg(long, value_enum, default_value_t = ScriptFormatArg::Csv)]
        format: ScriptFormatArg,
        /// 書き出した台本を、収録の基準として記録する（export/script-baseline.json。次からの書き出しで、
        /// 変わった台詞の備考に「再収録候補」と書く）
        #[arg(long)]
        baseline: bool,
        /// AI下書き（status: ai-draft）のシーンの台詞と地の文を省く（流れは残し、省いたことを地の文で示す）
        #[arg(long)]
        no_ai_drafts: bool,
        /// 書き出すキャラクター（ID または名前。複数指定可。T5-15）
        #[arg(long, value_name = "CHAR")]
        character: Vec<String>,
        /// 再収録候補（基準から変わった行と基準後に追加された行）だけを書き出す（T5-15）
        #[arg(long)]
        retakes_only: bool,
        /// キャラクターごとに別ファイル（export/script_<キャラID>.csv/.xlsx）へ分割書き出しする（T5-15）
        #[arg(long, conflicts_with = "output")]
        split_by_character: bool,
        /// 行コメント（notes/comments.yaml）を備考列へ転記する（T5-15）
        #[arg(long)]
        with_comments: bool,
        /// 書き出す先。省くと作品フォルダの export/script.csv（Excel 形式は export/script.xlsx）。`-` なら標準出力
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// 発注リスト（まだファイルの無い素材の表）を CSV（UTF-8 の BOM 付き、CRLF）で書き出す
    Orders {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 書き出す先。省くと作品フォルダの export/orders.csv。`-` なら標準出力
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// ルート単位の通読用のテキスト（ルビはなろう・カクヨム記法）を書き出す。`--route` も `--ending` も無ければ、
    /// 共通（ルートの無い作品は通し）とすべてのルートを export/text/ に書く
    Text {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// ルートの名前（シーンのメタ情報の route）
        #[arg(long, conflicts_with = "ending")]
        route: Option<String>,
        /// エンディングのID（そこまでの最短経路で読む）
        #[arg(long)]
        ending: Option<String>,
        /// 選んだ選択肢とエンディングの注記（〔選択：…〕）を書かない
        #[arg(long)]
        no_notes: bool,
        /// AI下書き（status: ai-draft）のシーンの台詞と地の文を省く（流れは残し、省いたことを地の文で示す）
        #[arg(long)]
        no_ai_drafts: bool,
        /// 多言語翻訳ファイル（i18n/<言語>.yaml）の訳文を適用して書き出す（T5-15）
        #[arg(long, value_name = "LANG")]
        lang: Option<String>,
        /// 書き出すファイル（`--route` か `--ending` で1つの経路を選んだときだけ使える）。省くと
        /// export/text/<経路の名前>.txt。`-` なら標準出力
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// 経路（共通・ルート・エンディング）ごとの EPUB 3 を、出力プロファイル（export/book.yaml）に従って書き出す
    Epub(BookArgs),
    /// 縦書きPDFを組むための印刷用の HTML（CSS の @page）を書き出す。PDF は Vivliostyle などで組む
    Pdf(BookArgs),
    /// Ren'Py のスクリプトを、出力プロファイル（export/renpy.yaml）に従って書き出す。書き出し先の
    /// game/scn/ を作り直す
    Renpy {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 書き出し先（Ren'Py のプロジェクトのフォルダ）。省くとプロファイルの output（既定は export/renpy）
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// AI下書き（status: ai-draft）のシーンの台詞と地の文を省く（流れは残し、省いたことを地の文で示す）
        #[arg(long)]
        no_ai_drafts: bool,
    },
    /// ティラノスクリプトのシナリオを、出力プロファイル（export/tyrano.yaml）に従って書き出す。書き出し先の
    /// data/scenario/scn/ と素材の data/*/scn/ を作り直す
    Tyrano {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 書き出し先（ティラノスクリプトのプロジェクトのフォルダ）。省くとプロファイルの output（既定は
        /// export/tyrano）
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// AI下書き（status: ai-draft）のシーンの台詞と地の文を省く（流れは残し、省いたことを地の文で示す）
        #[arg(long)]
        no_ai_drafts: bool,
    },
    /// 宴のシナリオ（シーンごとのシート）と設定のシート（Character・Texture・Sound・Param）を、出力プロファイル
    /// （export/utage.yaml）に従って Excel 形式で書き出す。書き出し先をまるごと作り直す
    Utage {
        /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
        #[arg(default_value = ".")]
        project: PathBuf,
        /// 書き出し先。省くとプロファイルの output（既定は export/utage）
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// AI下書き（status: ai-draft）のシーンの台詞と地の文を省く（流れは残し、省いたことを地の文で示す）
        #[arg(long)]
        no_ai_drafts: bool,
    },
    /// 作品フォルダの出力プロファイル export/<名前>.yaml のプラグイン（T3-14）
    #[command(external_subcommand)]
    Plugin(Vec<OsString>),
}

/// `scn export <プロファイル名>` の引数（作品フォルダの出力プロファイル export/<名前>.yaml のプラグイン。T3-14）。
#[derive(Parser)]
#[command(
    name = "scn export <プロファイル名>",
    about = "作品フォルダの出力プロファイル export/<名前>.yaml のプラグインで書き出す（template：テンプレートで\
             テキストを書く。command：IR の JSON を標準入力で渡して外部コマンドを実行する）"
)]
pub(crate) struct PluginArgs {
    /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
    #[arg(default_value = ".")]
    pub(crate) project: PathBuf,
    /// 書き出し先（テンプレートはファイルで、`-` なら標準出力。外部コマンドはフォルダ）。省くとプロファイルの
    /// output（既定は export/<名前>/ の中）
    #[arg(long, short)]
    pub(crate) output: Option<PathBuf>,
    /// AI下書き（status: ai-draft）のシーンの台詞と地の文を省く（流れは残し、省いたことを地の文で示す）
    #[arg(long)]
    pub(crate) no_ai_drafts: bool,
}

/// `scn export epub`・`scn export pdf` の引数。
#[derive(clap::Args)]
pub(crate) struct BookArgs {
    /// プロジェクトのフォルダ（project.toml のあるフォルダ）。省くと今のフォルダ
    #[arg(default_value = ".")]
    pub(crate) project: PathBuf,
    /// ルートの名前（シーンのメタ情報の route）
    #[arg(long, conflicts_with = "ending")]
    pub(crate) route: Option<String>,
    /// エンディングのID（そこまでの最短経路で読む）
    #[arg(long)]
    pub(crate) ending: Option<String>,
    /// 横書きにする（既定はプロファイルの writing、無ければ縦書き）
    #[arg(long)]
    pub(crate) horizontal: bool,
    /// 選んだ選択肢とエンディングの注記（〔選択：…〕）を書かない
    #[arg(long)]
    pub(crate) no_notes: bool,
    /// AI下書き（status: ai-draft）のシーンの台詞と地の文を省く（流れは残し、省いたことを地の文で示す）
    #[arg(long)]
    pub(crate) no_ai_drafts: bool,
    /// 書き出すファイル（`--route` か `--ending` で1つの経路を選んだときだけ使える）。省くと
    /// export/epub/<経路の名前>.epub（PDF は export/pdf/<経路の名前>.html）。`-` なら標準出力
    #[arg(long, short)]
    pub(crate) output: Option<PathBuf>,
    /// 印刷用の HTML を書いた後に、export/book.yaml の pdf_command を実行して PDF（HTML と同じ名前の .pdf）を組む
    /// （pdf だけ）
    #[arg(long)]
    pub(crate) typeset: bool,
}

/// 使い方や入出力の誤り（終了コード2）。
pub(crate) enum CliError {
    Read {
        path: PathBuf,
        source: io::Error,
    },
    Project(ProjectError),
    Write(io::Error),
    /// 安全に実行できない（`project.toml` のエラーのときの `fmt`）。
    Refused(String),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliError::Read { path, source } => {
                write!(f, "{} を読めません：{source}", path.display())
            }
            CliError::Project(e) => write!(f, "{e}"),
            CliError::Write(e) => write!(f, "出力に書けません：{e}"),
            CliError::Refused(message) => write!(f, "{message}"),
        }
    }
}

/// 終了コード。
pub(crate) const SUCCESS: u8 = 0;
pub(crate) const HAS_ERRORS: u8 = 1;
pub(crate) const FAILURE: u8 = 2;

/// コマンドを実行するスレッドのスタックの大きさ（アプリの解析のスレッドと同じ）。
const STACK_SIZE: usize = 64 * 1024 * 1024;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = thread::Builder::new()
        .name("scn".into())
        .stack_size(STACK_SIZE)
        .spawn(move || run(cli.command))
        .map_err(|e| CliError::Refused(format!("実行のスレッドを作れません：{e}")))
        .and_then(|worker| {
            worker
                .join()
                .unwrap_or_else(|_| Err(CliError::Refused("実行が途中で止まりました".into())))
        });
    match result {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("scn: {e}");
            ExitCode::from(FAILURE)
        }
    }
}

fn run(command: Command) -> Result<u8, CliError> {
    match command {
        Command::Parse { file, json } => run_parse(&file, json),
        Command::Ir { project, compact } => run_ir(&project, compact),
        Command::Check {
            project,
            stage,
            json,
        } => run_check(&project, stage, json),
        Command::Graph {
            project,
            level,
            json,
        } => run_graph(&project, level.into(), json),
        Command::New { dir, title } => run_new(&dir, title.as_deref()),
        Command::Lsp => run_lsp(),
        Command::Mcp { project, read_only } => run_mcp(&project, read_only),
        Command::FormatDoc { project, check } => run_format_doc(&project, check),
        Command::Fmt {
            project,
            check,
            json,
            provenance,
            model,
        } => run_fmt(
            &project,
            check,
            json,
            provenance.as_deref().zip(model.as_deref()),
        ),
        Command::Provenance {
            project,
            json,
            output,
            record,
            key,
            origin,
            task,
            model,
        } => {
            if let Some(file) = record {
                run_provenance_record(
                    &project,
                    &file,
                    &key,
                    &origin,
                    task.as_deref().unwrap_or(""),
                    model.as_deref().unwrap_or(""),
                    json,
                )
            } else {
                run_provenance(&project, json, output.as_deref())
            }
        }
        Command::Ai {
            what:
                AiCommand::Context {
                    task,
                    project,
                    scene,
                    tokens,
                    output_tokens,
                    route,
                    entry,
                    partner,
                    change,
                    message,
                    line,
                    code,
                    source,
                    strict_line_scope,
                    lang,
                    include_commented,
                    json,
                },
        } => run_ai_context(
            &project,
            &task,
            AiContextArgs {
                scene: scene.as_deref(),
                route: route.as_deref(),
                entry: entry.as_deref(),
                partner: partner.as_deref(),
                change: change.as_deref(),
                message: message.as_deref(),
                line: line.as_deref(),
                code: code.as_deref(),
                source: source.as_deref(),
                strict_line_scope,
                lang: lang.as_deref(),
                include_commented,
                tokens,
                output_tokens,
                json,
            },
        ),
        Command::Export {
            what:
                ExportCommand::Script {
                    project,
                    format,
                    baseline,
                    no_ai_drafts,
                    character,
                    retakes_only,
                    split_by_character,
                    with_comments,
                    output,
                },
        } => run_export_script(
            &project,
            format.into(),
            baseline,
            no_ai_drafts,
            scn_ext::script::ScriptFilter {
                characters: character,
                retakes_only,
                with_comments,
            },
            split_by_character,
            output.as_deref(),
        ),
        Command::Export {
            what:
                ExportCommand::Renpy {
                    project,
                    output,
                    no_ai_drafts,
                },
        } => run_export_renpy(&project, output.as_deref(), no_ai_drafts),
        Command::Export {
            what: ExportCommand::Epub(args),
        } => run_export_book(&args, false),
        Command::Export {
            what: ExportCommand::Pdf(args),
        } => run_export_book(&args, true),
        Command::Export {
            what:
                ExportCommand::Tyrano {
                    project,
                    output,
                    no_ai_drafts,
                },
        } => run_export_tyrano(&project, output.as_deref(), no_ai_drafts),
        Command::Export {
            what:
                ExportCommand::Utage {
                    project,
                    output,
                    no_ai_drafts,
                },
        } => run_export_utage(&project, output.as_deref(), no_ai_drafts),
        Command::Export {
            what: ExportCommand::Orders { project, output },
        } => run_export_orders(&project, output.as_deref()),
        Command::Export {
            what: ExportCommand::Plugin(args),
        } => run_export_plugin(&args),
        Command::Export {
            what:
                ExportCommand::Text {
                    project,
                    route,
                    ending,
                    no_notes,
                    no_ai_drafts,
                    lang,
                    output,
                },
        } => run_export_text(
            &project,
            route.as_deref(),
            ending.as_deref(),
            !no_notes,
            no_ai_drafts,
            lang.as_deref(),
            output.as_deref(),
        ),
    }
}

pub(crate) fn exit_code(diagnostics: &[IrDiagnostic]) -> u8 {
    let has_errors = diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error.as_str());
    if has_errors { HAS_ERRORS } else { SUCCESS }
}

/// 書き出しの結果を、終了コードにする。パイプの先が閉じた（`scn ir … | head` など）ときは
/// エラーを出さずに書き込みをやめ、終了コードは診断に従う（D037）。
pub(crate) fn finish(written: io::Result<()>, code: u8) -> Result<u8, CliError> {
    match written {
        Ok(()) => Ok(code),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(code),
        Err(e) => Err(CliError::Write(e)),
    }
}

/// 出力するパス。引数のフォルダに、プロジェクトのフォルダからの相対パスをつなげる（`.` なら相対パスだけ）。
pub(crate) fn display_path(dir: &Path, relative: &str) -> String {
    if dir == Path::new(".") {
        relative.to_owned()
    } else {
        join_display(dir, relative)
    }
}

/// フォルダに、プロジェクトのフォルダからの相対パス（区切りは `/`）をつなげて見せる。区切りは混ぜない：Windows では、
/// フォルダを `/` で書いたときだけ `/` でつなぎ、ほかは `\` にそろえる（ほかの OS は `Path::join` と同じ）。
pub(crate) fn join_display(dir: &Path, relative: &str) -> String {
    let dir = dir.display().to_string();
    if dir.is_empty() {
        return relative.to_owned();
    }
    let backslash = cfg!(windows) && !dir.contains('/');
    let relative = if backslash {
        relative.replace('/', "\\")
    } else {
        relative.to_owned()
    };
    let ends_with_sep = dir.ends_with('/') || (cfg!(windows) && dir.ends_with('\\'));
    let sep = if ends_with_sep {
        ""
    } else if backslash {
        "\\"
    } else {
        "/"
    };
    format!("{dir}{sep}{relative}")
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    /// コマンドの使い方の説明（`docs/guide/scn.md`。作品フォルダの `SCN.md`。T4-8、D082）。
    const GUIDE: &str = include_str!("../../../docs/guide/scn.md");

    /// 出力するパスの区切りを混ぜない（T4-31。Windows の CI で `samples/houkago\story/…` になっていた）。
    #[test]
    fn join_display_keeps_one_separator() {
        assert_eq!(
            join_display(Path::new("samples/houkago"), "story/a.scn"),
            "samples/houkago/story/a.scn"
        );
        assert_eq!(
            join_display(Path::new("dir/"), "story/a.scn"),
            "dir/story/a.scn"
        );
        assert_eq!(join_display(Path::new(""), "story/a.scn"), "story/a.scn");
        assert_eq!(display_path(Path::new("."), "story/a.scn"), "story/a.scn");
        if cfg!(windows) {
            assert_eq!(
                join_display(Path::new(r"samples\houkago"), "story/a.scn"),
                r"samples\houkago\story\a.scn"
            );
            assert_eq!(
                join_display(Path::new(r"C:\"), "story/a.scn"),
                r"C:\story\a.scn"
            );
        }
    }

    /// 完了条件：すべてのコマンドと長いオプションが、使い方の説明にある（コマンドやオプションを足したら説明も直す）。
    #[test]
    fn guide_covers_every_command_and_option() {
        fn walk(command: &clap::Command, path: &str, missing: &mut Vec<String>) {
            for sub in command.get_subcommands() {
                let name = sub.get_name();
                if name == "help" {
                    continue;
                }
                let full = format!("{path} {name}");
                // `scn export epub|pdf` のようにまとめて書いたものも数える。
                let written = GUIDE.contains(&format!("`{full}"))
                    || GUIDE.contains(&format!("{path} {name}|"))
                    || GUIDE.contains(&format!("|{name} ["));
                if !written {
                    missing.push(full.clone());
                }
                for arg in sub.get_arguments() {
                    if let Some(long) = arg.get_long()
                        && long != "help"
                        && !GUIDE.contains(&format!("--{long}"))
                    {
                        missing.push(format!("{full} --{long}"));
                    }
                }
                walk(sub, &full, missing);
            }
        }
        let mut missing = Vec::new();
        walk(&Cli::command(), "scn", &mut missing);
        for arg in PluginArgs::command().get_arguments() {
            if let Some(long) = arg.get_long()
                && long != "help"
                && !GUIDE.contains(&format!("--{long}"))
            {
                missing.push(format!("scn export <プロファイル名> --{long}"));
            }
        }
        assert!(GUIDE.contains("`scn export <プロファイル名>"));
        assert!(missing.is_empty(), "説明に無い：{missing:?}");
    }
}
