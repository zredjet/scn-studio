// Rust・TypeScript/TSX 用の 1 パス字句スキャナと共通ユーティリティ（T8-01〜T8-03 / D107）。
// 正規表現によるコメント除去が文字列や JSX テキスト内の `/*`・`//` を誤消去する問題を根絶する。

import { realpathSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

/** ロケール非依存の UTF-16 コードポイント比較。 */
export function cmpAscii(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

/** シンボリックリンクや Windows ドライブ文字大小差に耐える直接実行判定。 */
export function isDirectRun(importMetaUrl) {
  if (!process.argv[1]) return false;
  try {
    const selfPath = realpathSync(fileURLToPath(importMetaUrl));
    const entryPath = realpathSync(path.resolve(process.argv[1]));
    if (process.platform === "win32") {
      return selfPath.toLowerCase() === entryPath.toLowerCase();
    }
    return selfPath === entryPath;
  } catch {
    const selfPath = path.resolve(fileURLToPath(importMetaUrl));
    const entryPath = path.resolve(process.argv[1]);
    if (process.platform === "win32") {
      return selfPath.toLowerCase() === entryPath.toLowerCase();
    }
    return selfPath === entryPath;
  }
}

// Rust ソースからコメントと（オプションで）リテラルの中身をスペースへ置換する（改行は保持）。
// - 行コメント、入れ子対応ブロックコメント、通常/バイト/C/生文字列、文字/バイトリテラルに対応。
export function maskRust(src, { maskStrings = true } = {}) {
  const n = src.length;
  const out = new Array(n);
  let i = 0;

  const emitSpace = (ch) => (ch === "\n" ? "\n" : " ");

  while (i < n) {
    const ch = src[i];
    const next = src[i + 1];

    // 1. 行コメント
    if (ch === "/" && next === "/") {
      while (i < n && src[i] !== "\n") {
        out[i] = " ";
        i += 1;
      }
      continue;
    }

    // 2. 入れ子ブロックコメント
    if (ch === "/" && next === "*") {
      let depth = 1;
      out[i] = " ";
      out[i + 1] = " ";
      i += 2;
      while (i < n && depth > 0) {
        if (src[i] === "/" && src[i + 1] === "*") {
          depth += 1;
          out[i] = " ";
          out[i + 1] = " ";
          i += 2;
        } else if (src[i] === "*" && src[i + 1] === "/") {
          depth -= 1;
          out[i] = " ";
          out[i + 1] = " ";
          i += 2;
        } else {
          out[i] = emitSpace(src[i]);
          i += 1;
        }
      }
      continue;
    }

    // 3. 生文字列（r"...", r#"..."#, br#"..."#, cr#"..."#）
    const prevIsIdent = i > 0 && /[A-Za-z0-9_]/.test(src[i - 1]);
    if (
      !prevIsIdent &&
      (ch === "r" || ((ch === "b" || ch === "c") && next === "r"))
    ) {
      let j = ch === "r" ? i + 1 : i + 2;
      let hashes = 0;
      while (j < n && src[j] === "#") {
        hashes += 1;
        j += 1;
      }
      if (j < n && src[j] === '"') {
        const start = i;
        // 開始デリミタ
        for (let k = start; k <= j; k += 1) {
          out[k] = maskStrings ? " " : src[k];
        }
        i = j + 1;
        while (i < n) {
          if (src[i] === '"') {
            let h = 0;
            while (h < hashes && i + 1 + h < n && src[i + 1 + h] === "#") {
              h += 1;
            }
            if (h === hashes) {
              for (let k = i; k <= i + hashes; k += 1) {
                out[k] = maskStrings ? " " : src[k];
              }
              i += hashes + 1;
              break;
            }
          }
          out[i] = maskStrings ? emitSpace(src[i]) : src[i];
          i += 1;
        }
        continue;
      }
    }

    // 4. 通常文字列（"..." / b"..." / c"..."）
    if (
      ch === '"' ||
      (!prevIsIdent && (ch === "b" || ch === "c") && next === '"')
    ) {
      const start = i;
      if (ch !== '"') {
        out[i] = maskStrings ? " " : src[i];
        i += 1;
      }
      out[i] = maskStrings ? " " : src[i];
      i += 1;
      while (i < n) {
        const c = src[i];
        if (c === "\\") {
          out[i] = maskStrings ? " " : c;
          if (i + 1 < n) {
            out[i + 1] = maskStrings ? emitSpace(src[i + 1]) : src[i + 1];
            i += 2;
          } else {
            i += 1;
          }
          continue;
        }
        out[i] = maskStrings ? emitSpace(c) : c;
        i += 1;
        if (c === '"') break;
      }
      if (start === i) i += 1;
      continue;
    }

    // 5. 文字リテラル（'a', '\'', '\u{...}', b'{'）— ライフタイム `'a` / `'static` は保持する。
    if (ch === "'" || (!prevIsIdent && ch === "b" && next === "'")) {
      const quotePos = ch === "'" ? i : i + 1;
      const after = src[quotePos + 1];
      let endQuote = -1;
      if (after === "\\") {
        // エスケープ文字リテラル：対応する `'` を同一行内の最大 12 文字以内で探す。
        let k = quotePos + 2;
        if (k < n) k += 1;
        while (k < n && k < quotePos + 16 && src[k] !== "\n") {
          if (src[k] === "'") {
            endQuote = k;
            break;
          }
          k += 1;
        }
      } else if (after && after !== "\n" && after !== "'") {
        // サロゲートペアを含む 1 コードポイント直後が `'` なら文字リテラル。
        const cp = src.codePointAt(quotePos + 1);
        const step = cp !== undefined && cp > 0xffff ? 2 : 1;
        if (src[quotePos + 1 + step] === "'") {
          endQuote = quotePos + 1 + step;
        }
      }
      if (endQuote > quotePos) {
        for (let k = i; k <= endQuote; k += 1) {
          out[k] = maskStrings ? " " : src[k];
        }
        i = endQuote + 1;
        continue;
      }
    }

    out[i] = ch;
    i += 1;
  }

  return out.join("");
}

/**
 * マスク済み Rust ソース（`maskRust(src)` 済）から、`#[cfg(test)]` が付いた単一項目
 * （`mod tests { ... }` / `fn ... { ... }` / `mod foo;` 等）の範囲だけをスペース置換して除く。
 * ファイル途中のテストモジュール後ろにある本番コードは保持する。
 */
export function stripCfgTestItems(rawSrc, { maskStrings = true } = {}) {
  const masked = maskRust(rawSrc, { maskStrings });
  const chars = masked.split("");
  const n = chars.length;

  // `#[cfg(test)]`（空白・改行許容）を探索し、直後の属性・可視性・項目本体のみマスクする。
  const cfgRe = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/g;
  for (const match of masked.matchAll(cfgRe)) {
    let i = match.index;
    const attrEnd = match.index + match[0].length;
    // 属性自体もマスクする
    for (let k = i; k < attrEnd; k += 1) {
      if (chars[k] !== "\n") chars[k] = " ";
    }
    i = attrEnd;

    // 続く空白と他の属性 `#[...]` をスキップ
    while (i < n) {
      while (i < n && /\s/.test(chars[i])) i += 1;
      if (chars[i] === "#" && chars[i + 1] === "[") {
        let bDepth = 0;
        while (i < n) {
          if (chars[i] === "[") bDepth += 1;
          else if (chars[i] === "]") {
            bDepth -= 1;
            if (bDepth === 0) {
              i += 1;
              break;
            }
          }
          i += 1;
        }
        continue;
      }
      break;
    }

    // 次の `{` または `;` まで進み、`{` なら対応する `}` まで、`；` なら `;` までをマスクする。
    while (i < n && chars[i] !== "{" && chars[i] !== ";") {
      if (chars[i] !== "\n") chars[i] = " ";
      i += 1;
    }
    if (i < n && chars[i] === ";") {
      chars[i] = " ";
    } else if (i < n && chars[i] === "{") {
      let depth = 0;
      while (i < n) {
        const c = chars[i];
        if (c === "{") depth += 1;
        else if (c === "}") depth -= 1;
        if (c !== "\n") chars[i] = " ";
        i += 1;
        if (depth === 0) break;
      }
    }
  }
  return chars.join("");
}

// TypeScript / TSX 用の 1 パス字句スキャナ。
// コメントをスペース置換し、文字列・テンプレートリテラル・正規表現・JSX テキスト内のスラッシュ記号を保護する。
export function maskTs(src, { maskStrings = false, isTsx = false } = {}) {
  const n = src.length;
  const out = new Array(n);
  let i = 0;
  // 直前の有意トークン文字（JSX テキスト判定や除算 vs 正規表現のヒント用）
  let prevSig = "";

  const emitSpace = (ch) => (ch === "\n" ? "\n" : " ");

  const scanTemplate = () => {
    out[i] = maskStrings ? " " : src[i];
    i += 1;
    while (i < n) {
      const c = src[i];
      if (c === "\\") {
        out[i] = maskStrings ? " " : c;
        if (i + 1 < n) {
          out[i + 1] = maskStrings ? emitSpace(src[i + 1]) : src[i + 1];
          i += 2;
        } else {
          i += 1;
        }
        continue;
      }
      if (c === "$" && src[i + 1] === "{") {
        out[i] = maskStrings ? " " : "$";
        out[i + 1] = maskStrings ? " " : "{";
        i += 2;
        let depth = 1;
        while (i < n && depth > 0) {
          const tc = src[i];
          if (tc === "{") {
            depth += 1;
            out[i] = tc;
            i += 1;
          } else if (tc === "}") {
            depth -= 1;
            out[i] = maskStrings && depth === 0 ? " " : tc;
            i += 1;
          } else {
            stepOne();
          }
        }
        continue;
      }
      out[i] = maskStrings ? emitSpace(c) : c;
      i += 1;
      if (c === "`") break;
    }
  };

  const stepOne = () => {
    const ch = src[i];
    const next = src[i + 1];

    // 1. 行コメント `//`
    if (ch === "/" && next === "/") {
      // TSX テキスト内の `//` を誤認しないよう、直前が日本語やパス文字なら無視しない（JS コードでは `//` は必ずコメント）。
      while (i < n && src[i] !== "\n") {
        out[i] = " ";
        i += 1;
      }
      return;
    }

    // 2. ブロックコメント `/* ... */`
    if (ch === "/" && next === "*") {
      // TSX テキスト内の `ai/*.yaml` / `data/*/scn/` 等（直前が英数字・パス記号）はコメントではない。
      const prevChar = i > 0 ? src[i - 1] : "";
      const isGlobInJsxText = isTsx && /[A-Za-z0-9_.\-）)]/.test(prevChar);
      if (!isGlobInJsxText) {
        out[i] = " ";
        out[i + 1] = " ";
        i += 2;
        while (i < n) {
          if (src[i] === "*" && src[i + 1] === "/") {
            out[i] = " ";
            out[i + 1] = " ";
            i += 2;
            break;
          }
          out[i] = emitSpace(src[i]);
          i += 1;
        }
        return;
      }
    }

    // 3. 文字列リテラル `'...'` / `"..."`
    if (ch === "'" || ch === '"') {
      const quote = ch;
      out[i] = maskStrings ? " " : quote;
      i += 1;
      while (i < n) {
        const c = src[i];
        if (c === "\\") {
          out[i] = maskStrings ? " " : c;
          if (i + 1 < n) {
            out[i + 1] = maskStrings ? emitSpace(src[i + 1]) : src[i + 1];
            i += 2;
          } else {
            i += 1;
          }
          continue;
        }
        out[i] = maskStrings ? emitSpace(c) : c;
        i += 1;
        if (c === quote) break;
      }
      prevSig = quote;
      return;
    }

    // 4. テンプレートリテラル `` `...` ``
    if (ch === "`") {
      scanTemplate();
      prevSig = "`";
      return;
    }

    // 5. 正規表現リテラル `/.../`（直前の有意文字が演算子・区切り・括弧のとき、同一行内で閉じるもの）
    if (
      ch === "/" &&
      next !== "/" &&
      next !== "*" &&
      (prevSig === "" || "([{:;,=!?&|+-*%^~<>".includes(prevSig))
    ) {
      let k = i + 1;
      let inClass = false;
      let closed = -1;
      while (k < n && src[k] !== "\n") {
        if (src[k] === "\\") {
          k += 2;
          continue;
        }
        if (src[k] === "[") inClass = true;
        else if (src[k] === "]") inClass = false;
        else if (src[k] === "/" && !inClass) {
          closed = k;
          break;
        }
        k += 1;
      }
      if (closed > i) {
        for (let p = i; p <= closed; p += 1) {
          out[p] = maskStrings ? " " : src[p];
        }
        i = closed + 1;
        prevSig = "/";
        return;
      }
    }

    out[i] = ch;
    if (!/\s/.test(ch)) prevSig = ch;
    i += 1;
  };

  while (i < n) {
    stepOne();
  }
  return out.join("");
}

/** 開始括弧 `openIdx`（`(` / `{` / `[`）に対応する閉じ括弧位置を返す（マスク済み文字列用）。 */
export function findMatchingDelimiter(maskedSrc, openIdx, openCh, closeCh) {
  let depth = 0;
  for (let i = openIdx; i < maskedSrc.length; i += 1) {
    const c = maskedSrc[i];
    if (c === openCh) depth += 1;
    else if (c === closeCh) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}
