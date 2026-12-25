/**
 * Clean Rust & SQL display formatter and lightweight syntax highlighter
 * for `fn` bodies, `ord:` rules, guard expressions, and repo SQL queries.
 */

export type CodeTokenTone =
  | "kw"
  | "type"
  | "str"
  | "num"
  | "macro"
  | "param"
  | "op"
  | "plain";

export interface CodeSpan {
  text: string;
  tone: CodeTokenTone;
}

/**
 * Split input into segments preserving string & char/byte-char literals verbatim
 * so spacing cleanups only touch code tokens.
 */
function splitLiterals(src: string): Array<{ text: string; literal: boolean }> {
  const out: Array<{ text: string; literal: boolean }> = [];
  let buf = "";
  let i = 0;

  const flush = (literal: boolean) => {
    if (buf) {
      out.push({ text: buf, literal });
      buf = "";
    }
  };

  while (i < src.length) {
    const ch = src[i];
    // Raw string r#"..."# or r"..."
    if (ch === "r" && (src[i + 1] === '"' || src[i + 1] === "#")) {
      let hashes = 0;
      let j = i + 1;
      while (src[j] === "#") {
        hashes++;
        j++;
      }
      if (src[j] === '"') {
        flush(false);
        const start = i;
        j++;
        const closer = '"' + "#".repeat(hashes);
        const end = src.indexOf(closer, j);
        i = end === -1 ? src.length : end + closer.length;
        out.push({ text: src.slice(start, i), literal: true });
        continue;
      }
    }
    // Normal string literal "..."
    if (ch === '"') {
      flush(false);
      const start = i;
      i++;
      while (i < src.length) {
        if (src[i] === "\\") {
          i += 2;
        } else if (src[i] === '"') {
          i++;
          break;
        } else {
          i++;
        }
      }
      out.push({ text: src.slice(start, i), literal: true });
      continue;
    }
    // Byte/char literal: b'a', '\'', '\u{2019}' (avoid Rust lifetimes like 'a or '_)
    if (
      (ch === "b" && src[i + 1] === "'") ||
      (ch === "'" && isCharLiteral(src, i))
    ) {
      flush(false);
      const start = i;
      if (ch === "b") i++;
      i++; // skip opening '
      while (i < src.length) {
        if (src[i] === "\\") {
          i += 2;
        } else if (src[i] === "'") {
          i++;
          break;
        } else {
          i++;
        }
      }
      out.push({ text: src.slice(start, i), literal: true });
      continue;
    }

    buf += ch;
    i++;
  }
  flush(false);
  return out;
}

function isCharLiteral(src: string, idx: number): boolean {
  if (src[idx] !== "'") return false;
  if (src[idx + 1] === "\\") {
    const close = src.indexOf("'", idx + 2);
    return close !== -1 && close - idx <= 12;
  }
  return src[idx + 2] === "'";
}

/**
 * Split a long `Result<Ok, Err>` return type into readable multi-line form
 * for docs.rs-style function signature headers.
 */
export function splitResultReturnType(raw: string): { head: string; args: string[] } | null {
  const clean = normalizeRustSpacing(raw);
  if (clean.length <= 42) return null;
  const open = clean.indexOf("<");
  if (open === -1 || !clean.endsWith(">")) return null;
  const head = clean.slice(0, open).trim();
  const inner = clean.slice(open + 1, -1).trim();
  const args: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < inner.length; i++) {
    const ch = inner[i];
    if (ch === "<" || ch === "(" || ch === "[") depth++;
    else if (ch === ">" || ch === ")" || ch === "]") depth = Math.max(0, depth - 1);
    else if (ch === "," && depth === 0) {
      const part = inner.slice(start, i).trim();
      if (part) args.push(part);
      start = i + 1;
    }
  }
  const tail = inner.slice(start).trim();
  if (tail) args.push(tail);
  if (args.length < 2) return null;
  return { head, args };
}

/** Fix token-stream spacing artifacts left by syn/quote. */
export function normalizeRustSpacing(raw: string): string {
  const segs = splitLiterals(raw.trim());
  const cleaned = segs
    .map((seg) => {
      if (seg.literal) return seg.text;
      let s = seg.text;
      // Spaces before punctuation & generic angle brackets
      s = s.replace(/\s+;/g, ";");
      s = s.replace(/\s+!/g, "!");
      s = s.replace(/([A-Za-z0-9_)\]])\s+\[/g, "$1[");
      s = s.replace(/\b([A-Z][A-Za-z0-9_]*)\s+<\s*/g, "$1<");
      s = s.replace(/,\s*>/g, ">");
      s = s.replace(/&\s+\[/g, "&[");
      // Macro / keyword parens
      s = s.replace(/\b(match|if|while|for)\(/g, "$1 (");
      s = s.replace(/,\(/g, ", (");
      s = s.replace(/=>\(/g, "=> (");
      s = s.replace(/=>\{/g, "=> {");
      s = s.replace(/=>([^\s])/g, "=> $1");
      // Reference / deref spacing
      s = s.replace(/&\s+mut\s+\*\s+/g, "&mut *");
      s = s.replace(/&mut\s+\*\s+/g, "&mut *");
      s = s.replace(/&\s+mut\b/g, "&mut");
      s = s.replace(/&\s+'/g, "&'");
      s = s.replace(/([=(,:\[]\s*)&\s+([A-Za-z_])/g, "$1&$2");
      s = s.replace(/^&\s+([A-Za-z_])/g, "&$1");
      s = s.replace(/([=!<>])=&/g, "$1= &");
      s = s.replace(/=&/g, "= &");
      // Closure pipes: `| |` -> `||`, `| x |` -> `|x|`
      s = s.replace(/\|\s+\|/g, "||");
      s = s.replace(
        /([(,=\s]|move\s)\|\s+([^|;{}]{1,60}?)\s+\|/g,
        (_m, pre, inner) => `${pre}|${inner.replace(/:\s*&/g, ": &").trim()}|`,
      );
      // Comparison operators stuck to identifiers (avoiding generic `<T>` / turbofish)
      s = s.replace(/([a-z0-9_)\]])<([a-z0-9_(&])/g, "$1 < $2");
      s = s.replace(/([a-z0-9_)\]])>([a-z0-9_(&])/g, "$1 > $2");
      s = s.replace(/([a-z0-9_)\]])<=([a-z0-9_(&])/g, "$1 <= $2");
      s = s.replace(/([a-z0-9_)\]])>=([a-z0-9_(&])/g, "$1 >= $2");
      s = s.replace(/([a-z0-9_)\]])==([a-z0-9_(&])/g, "$1 == $2");
      s = s.replace(/([a-z0-9_)\]])!=([a-z0-9_(&])/g, "$1 != $2");
      s = s.replace(/\s+\.\.=\s+/g, "..=");
      s = s.replace(/([A-Za-z0-9_'])\s+\.\.=/g, "$1..=");
      // Clean trailing comma before closing paren/bracket when single-line
      s = s.replace(/,\s*\)/g, ")");
      s = s.replace(/,\s*\]/g, "]");
      return s;
    })
    .join("");

  return cleaned.replace(/ {2,}/g, " ").trim();
}

function findMatchingClose(src: string, openIdx: number, openCh: string, closeCh: string): number {
  let depth = 0;
  let i = openIdx;
  while (i < src.length) {
    const ch = src[i];
    if (ch === '"') {
      i++;
      while (i < src.length) {
        if (src[i] === "\\") i += 2;
        else if (src[i] === '"') {
          i++;
          break;
        } else i++;
      }
      continue;
    }
    if (ch === "'" && isCharLiteral(src, i)) {
      i++;
      while (i < src.length) {
        if (src[i] === "\\") i += 2;
        else if (src[i] === "'") {
          i++;
          break;
        } else i++;
      }
      continue;
    }
    if (ch === openCh) depth++;
    else if (ch === closeCh) {
      depth--;
      if (depth === 0) return i;
    }
    i++;
  }
  return -1;
}

const CHAIN_BREAKS = [
  ".then_with(",
  ".flat_map(",
  ".filter_map(",
  ".filter(",
  ".map(",
  ".and_then(",
  ".or_else(",
  ".unwrap_or_else(",
  ".unwrap_or_default(",
  ".unwrap_or(",
  ".into_iter(",
  ".collect(",
  ".fetch_all(",
  ".fetch_one(",
  ".fetch_optional(",
  ".bind(",
];

/**
 * Pretty-print single-line Rust expression / fn body into clean multi-line Rust.
 */
export function formatRustCode(raw: string): string {
  const s = normalizeRustSpacing(raw);
  if (!s) return "";
  if (s.length <= 78 && !s.includes(";")) return s;

  const indentUnit = "  ";
  let indent = 0;
  let out = "";
  let lineLen = 0;

  // Track which open `{` were expanded to multi-line, whether they belong to a `match`,
  // and the enclosing paren/bracket depths so nested closures & match-inside-call format cleanly.
  const braceStack: Array<{
    multiline: boolean;
    isMatch: boolean;
    parenDepth: number;
    bracketDepth: number;
  }> = [];
  let parenDepth = 0;
  let bracketDepth = 0;

  const newline = (extra = 0) => {
    out = out.replace(/[ \t]+$/, "");
    const pad = indentUnit.repeat(Math.max(0, indent + extra));
    out += "\n" + pad;
    lineLen = pad.length;
  };

  const push = (str: string) => {
    out += str;
    const lastNl = str.lastIndexOf("\n");
    if (lastNl === -1) lineLen += str.length;
    else lineLen = str.length - lastNl - 1;
  };

  let i = 0;
  while (i < s.length) {
    const ch = s[i];

    // String literals verbatim
    if (ch === '"') {
      const start = i;
      i++;
      while (i < s.length) {
        if (s[i] === "\\") i += 2;
        else if (s[i] === '"') {
          i++;
          break;
        } else i++;
      }
      push(s.slice(start, i));
      continue;
    }
    // Byte/char literals verbatim
    if ((ch === "b" && s[i + 1] === "'") || (ch === "'" && isCharLiteral(s, i))) {
      const start = i;
      if (ch === "b") i++;
      i++;
      while (i < s.length) {
        if (s[i] === "\\") i += 2;
        else if (s[i] === "'") {
          i++;
          break;
        } else i++;
      }
      push(s.slice(start, i));
      continue;
    }

    if (ch === "(") {
      parenDepth++;
      push("(");
      i++;
      continue;
    }
    if (ch === ")") {
      parenDepth = Math.max(0, parenDepth - 1);
      push(")");
      i++;
      continue;
    }
    if (ch === "[") {
      bracketDepth++;
      push("[");
      i++;
      continue;
    }
    if (ch === "]") {
      bracketDepth = Math.max(0, bracketDepth - 1);
      push("]");
      i++;
      continue;
    }

    if (ch === "{") {
      const closeIdx = findMatchingClose(s, i, "{", "}");
      const inner = closeIdx === -1 ? s.slice(i + 1) : s.slice(i + 1, closeIdx);
      const beforeTrim = out.trimEnd();
      const isMatch = /\bmatch\b[^;{}]*$/.test(beforeTrim) && inner.includes("=>");
      const isShortStruct =
        !isMatch &&
        inner.length <= 64 &&
        !inner.includes(";") &&
        !inner.includes("{") &&
        !inner.includes("=>");

      if (isShortStruct) {
        braceStack.push({ multiline: false, isMatch: false, parenDepth, bracketDepth });
        push("{");
        i++;
      } else {
        braceStack.push({ multiline: true, isMatch, parenDepth, bracketDepth });
        push("{");
        indent++;
        newline();
        i++;
        while (s[i] === " ") i++;
      }
      continue;
    }

    if (ch === "}") {
      const top = braceStack.pop() ?? {
        multiline: false,
        isMatch: false,
        parenDepth: 0,
        bracketDepth: 0,
      };
      if (top.multiline) {
        indent = Math.max(0, indent - 1);
        newline();
        push("}");
        i++;
        while (s[i] === " ") i++;
        const next = s.slice(i);
        // Stay inline before `else`, `;`, `,`, `)`, `.`, `]`
        if (next.startsWith("else")) {
          push(" ");
        } else if (
          next.length > 0 &&
          !next.startsWith(";") &&
          !next.startsWith(",") &&
          !next.startsWith(")") &&
          !next.startsWith(".") &&
          !next.startsWith("]") &&
          !next.startsWith("}")
        ) {
          newline();
        }
      } else {
        push("}");
        i++;
      }
      continue;
    }

    const curBrace = braceStack[braceStack.length - 1];
    const atBlockParen = curBrace ? parenDepth === curBrace.parenDepth : parenDepth === 0;
    const atBlockBracket = curBrace ? bracketDepth === curBrace.bracketDepth : bracketDepth === 0;

    if (ch === ";" && atBlockParen && atBlockBracket) {
      push(";");
      i++;
      while (s[i] === " ") i++;
      if (i < s.length && s[i] !== "}") {
        newline();
      }
      continue;
    }

    // Break match arms on comma at match-body depth (even when match is nested inside a call)
    if (ch === "," && atBlockParen && atBlockBracket && curBrace?.isMatch) {
      push(",");
      i++;
      while (s[i] === " ") i++;
      if (i < s.length && s[i] !== "}") {
        newline();
      }
      continue;
    }

    // Break long method chains onto aligned continuation lines
    if (ch === "." && lineLen >= 52) {
      const rest = s.slice(i);
      if (CHAIN_BREAKS.some((prefix) => rest.startsWith(prefix))) {
        newline(1);
        push(".");
        i++;
        continue;
      }
    }

    push(ch);
    i++;
  }

  return out.replace(/\n[ \t]+\n/g, "\n").trim();
}

/** Format a PostgreSQL query string into clean multi-line SQL. */
export function formatSql(raw: string): string {
  const s = raw.replace(/\s+/g, " ").trim();
  if (!s) return "";
  if (s.length <= 72) return s;

  const segs = splitLiterals(s);
  const formatted = segs
    .map((seg) => {
      if (seg.literal) return seg.text;
      let t = seg.text;
      t = t.replace(
        /\s+(FROM|LEFT\s+OUTER\s+JOIN|LEFT\s+JOIN|RIGHT\s+JOIN|INNER\s+JOIN|FULL\s+JOIN|CROSS\s+JOIN|JOIN|WHERE|GROUP\s+BY|HAVING|ORDER\s+BY|LIMIT|OFFSET|RETURNING|ON\s+CONFLICT|SET|VALUES|UNION\s+ALL|UNION)\b/gi,
        "\n$1",
      );
      t = t.replace(/\s+(AND|OR)\s+/gi, "\n  $1 ");
      return t;
    })
    .join("");

  return formatted.trim();
}

const RUST_KEYWORDS = new Set([
  "let",
  "mut",
  "fn",
  "pub",
  "match",
  "if",
  "else",
  "loop",
  "while",
  "for",
  "in",
  "return",
  "break",
  "continue",
  "move",
  "async",
  "await",
  "ref",
  "as",
  "impl",
  "where",
  "struct",
  "enum",
  "true",
  "false",
  "self",
  "Self",
  "crate",
  "super",
]);

const SQL_KEYWORDS = new Set([
  "SELECT",
  "FROM",
  "WHERE",
  "AND",
  "OR",
  "NOT",
  "IN",
  "IS",
  "NULL",
  "TRUE",
  "FALSE",
  "AS",
  "ON",
  "LEFT",
  "RIGHT",
  "INNER",
  "OUTER",
  "FULL",
  "CROSS",
  "JOIN",
  "ORDER",
  "BY",
  "GROUP",
  "HAVING",
  "LIMIT",
  "OFFSET",
  "ASC",
  "DESC",
  "EXISTS",
  "DISTINCT",
  "INSERT",
  "INTO",
  "VALUES",
  "UPDATE",
  "SET",
  "DELETE",
  "RETURNING",
  "CONFLICT",
  "DO",
  "NOTHING",
  "CASE",
  "WHEN",
  "THEN",
  "ELSE",
  "END",
  "ANY",
  "ALL",
  "UNION",
  "WITH",
  "COALESCE",
  "COUNT",
  "SUM",
  "MAX",
  "MIN",
]);

const RUST_TOKEN_RE =
  /(r#*"[\s\S]*?"#*|"(?:\\.|[^"\\])*"|b?'(?:\\.|[^'\\])'|\b[A-Za-z_][A-Za-z0-9_]*!|\b[A-Z][A-Za-z0-9_]*\b|\b[a-z_][A-Za-z0-9_]*\b|\b\d+(?:_\d+)*(?:\.\d+)?\b|=>|->|::|&&|\|\||[!=<>]=)/g;

export function tokenizeRust(code: string): CodeSpan[] {
  const spans: CodeSpan[] = [];
  let last = 0;
  RUST_TOKEN_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = RUST_TOKEN_RE.exec(code)) !== null) {
    if (m.index > last) {
      spans.push({ text: code.slice(last, m.index), tone: "plain" });
    }
    const tok = m[0];
    let tone: CodeTokenTone = "plain";
    if (tok.startsWith('"') || tok.startsWith('r"') || tok.startsWith("r#") || tok.startsWith("'") || tok.startsWith("b'")) {
      tone = "str";
    } else if (tok.endsWith("!")) {
      tone = "macro";
    } else if (RUST_KEYWORDS.has(tok)) {
      tone = "kw";
    } else if (/^[A-Z]/.test(tok)) {
      tone = "type";
    } else if (/^\d/.test(tok)) {
      tone = "num";
    } else if (/^(?:=>|->|::|&&|\|\||[!=<>]=)$/.test(tok)) {
      tone = "op";
    }
    spans.push({ text: tok, tone });
    last = m.index + tok.length;
  }
  if (last < code.length) {
    spans.push({ text: code.slice(last), tone: "plain" });
  }
  return spans;
}

const SQL_TOKEN_RE =
  /('(?:''|[^'])*'|\$\d+|\b[A-Za-z_][A-Za-z0-9_]*\b|\b\d+(?:\.\d+)?\b|::|&&|<>|!=|<=|>=)/g;

export function tokenizeSql(sql: string): CodeSpan[] {
  const spans: CodeSpan[] = [];
  let last = 0;
  SQL_TOKEN_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = SQL_TOKEN_RE.exec(sql)) !== null) {
    if (m.index > last) {
      spans.push({ text: sql.slice(last, m.index), tone: "plain" });
    }
    const tok = m[0];
    let tone: CodeTokenTone = "plain";
    if (tok.startsWith("'")) {
      tone = "str";
    } else if (tok.startsWith("$")) {
      tone = "param";
    } else if (SQL_KEYWORDS.has(tok.toUpperCase())) {
      tone = "kw";
    } else if (/^\d/.test(tok)) {
      tone = "num";
    } else if (/^(?:::|&&|<>|!=|<=|>=)$/.test(tok)) {
      tone = "op";
    }
    spans.push({ text: tok, tone });
    last = m.index + tok.length;
  }
  if (last < sql.length) {
    spans.push({ text: sql.slice(last), tone: "plain" });
  }
  return spans;
}
