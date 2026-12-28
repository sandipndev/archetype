export interface RustToken {
  text: string;
  kind: "keyword" | "self" | "macro" | "string" | "number" | "ident" | "plain";
}

const RUST_KEYWORDS = new Set([
  "let",
  "mut",
  "if",
  "else",
  "while",
  "for",
  "in",
  "match",
  "return",
  "move",
  "as",
  "ref",
  "pub",
  "fn",
  "where",
  "const",
  "loop",
  "break",
  "continue",
  "true",
  "false",
  "impl",
  "dyn",
]);

/**
 * Split source into alternating code and literal (string / char / byte-char) segments
 * so spacing normalization never mutates inside quotes.
 */
function splitLiterals(src: string): { isLiteral: boolean; text: string }[] {
  const segs: { isLiteral: boolean; text: string }[] = [];
  let i = 0;
  let codeStart = 0;

  const flushCode = (end: number) => {
    if (end > codeStart) {
      segs.push({ isLiteral: false, text: src.slice(codeStart, end) });
    }
  };

  while (i < src.length) {
    const c = src[i];

    // Byte string literal b"..." or regular string literal "..."
    if (c === '"' || (c === "b" && src[i + 1] === '"' && (i === 0 || !/[A-Za-z0-9_]/.test(src[i - 1])))) {
      flushCode(i);
      const start = i;
      if (c === "b") i++;
      i++; // opening "
      while (i < src.length) {
        if (src[i] === "\\" && i + 1 < src.length) {
          i += 2;
        } else if (src[i] === '"') {
          i++;
          break;
        } else {
          i++;
        }
      }
      segs.push({ isLiteral: true, text: src.slice(start, i) });
      codeStart = i;
      continue;
    }

    // Byte char literal b'x' / b'\n' or char literal 'x' / '\n' (NOT lifetimes like 'static or 'a)
    const isByteChar =
      c === "b" && src[i + 1] === "'" && (i === 0 || !/[A-Za-z0-9_]/.test(src[i - 1]));
    const isChar = c === "'";
    if (isByteChar || isChar) {
      const qPos = isByteChar ? i + 1 : i;
      let endQuote = -1;
      if (src[qPos + 1] === "\\" && qPos + 3 < src.length) {
        // Escaped char like '\n', '\x7f', '\u{...}'
        const close = src.indexOf("'", qPos + 2);
        if (close !== -1 && close - qPos <= 10) endQuote = close;
      } else if (qPos + 2 < src.length && src[qPos + 2] === "'") {
        // Single char like ' ' or '~'
        endQuote = qPos + 2;
      }
      if (endQuote !== -1) {
        flushCode(i);
        segs.push({ isLiteral: true, text: src.slice(i, endQuote + 1) });
        i = endQuote + 1;
        codeStart = i;
        continue;
      }
    }

    i++;
  }

  flushCode(src.length);
  return segs;
}

function normalizeCodeSegment(s: string): string {
  let out = s;
  // Normalize `& 'static` / `& str` / `& PaymentReference` / `& mut `
  out = out.replace(/&\s+'/g, "&'");
  out = out.replace(/&\s+mut\b/g, "&mut");
  out = out.replace(/(^|[^&])&\s+([A-Za-z_(\[])/g, "$1&$2");
  // Macro spacing: `assert !(` -> `assert!(`
  out = out.replace(/\b([a-zA-Z_][a-zA-Z0-9_]*)\s+!\s*([(\[{])/g, "$1!$2");
  // Indexing: `bytes [0]` -> `bytes[0]`
  out = out.replace(/([a-zA-Z0-9_)\]])\s+\[/g, "$1[");
  // Range operators: `1 ..= MAX` -> `1..=MAX`, `0 .. len` -> `0..len` (preserve `, ..` struct rest patterns)
  out = out.replace(/([A-Za-z0-9_)\]])\s+\.\.=\s+/g, "$1..=");
  out = out.replace(/([A-Za-z0-9_)\]])\s+\.\.\s+([A-Za-z0-9_(])/g, "$1..$2");
  // Spaces before punctuation
  out = out.replace(/\s+;/g, ";");
  out = out.replace(/\s+,/g, ",");
  out = out.replace(/\(\s+/g, "(");
  out = out.replace(/\s+\)/g, ")");
  out = out.replace(/,\s*\)/g, ")");
  out = out.replace(/\s+\?/g, "?");
  // Empty closure `| |` -> `||`
  out = out.replace(/\|\s+\|/g, "||");
  // Closure parameter spacing: `| values |` -> `|values|`, `| (a, b) |` -> `|(a, b)|`, `| _, e |` -> `|_, e|`
  out = out.replace(
    /([(,=]\s*(?:move\s+)?)\|\s*([^|]+?)\s*\|/g,
    (_, prefix: string, params: string) => `${prefix}|${params.trim()}|`,
  );
  // Associated type binding `Item =(` -> `Item = (`
  out = out.replace(/=\s*\(/g, "= (");
  // Binary `<` in conditions like `while i<bytes.len()` (lowercase ident before `<`)
  out = out.replace(/(\b[a-z_][a-z0-9_]*)<([a-z0-9_])/g, "$1 < $2");
  // Unary deref `* status` -> `*status` (after `(`, `,`, `=`, `=> `, `{`, ` `)
  out = out.replace(/([(,={]\s*|=>\s+)\*\s+([a-zA-Z_])/g, "$1*$2");
  // Trailing comma right before `}` in inline struct literal `{ kind: x, value, }` -> `{ kind: x, value }`
  out = out.replace(/,\s*\}/g, " }");
  // Multiple spaces -> single space
  out = out.replace(/ {2,}/g, " ");
  return out;
}

/** Clean up Rust `quote!` token-stream spacing without touching string/char literals. */
export function cleanRustSpacing(src: string): string {
  if (!src) return "";
  const segs = splitLiterals(src);
  let joined = segs
    .map((seg) => (seg.isLiteral ? seg.text : normalizeCodeSegment(seg.text)))
    .join("");
  // Post-pass across literal boundaries (e.g. `assert !(... "msg" )` -> `assert!(... "msg")`)
  joined = joined
    .replace(/(["'])\s+\)/g, "$1)")
    .replace(/(["'])\s+,/g, "$1,")
    .replace(/(["'])\s+;/g, "$1;")
    .replace(/;\s*([^\s])/g, "; $1")
    .trim();
  return joined;
}

/**
 * Find the matching closing brace `}` for an opening `{` at `openIdx`,
 * skipping strings, char literals, and nested braces.
 */
function findMatchingBrace(s: string, openIdx: number): number {
  let depth = 0;
  let i = openIdx;
  while (i < s.length) {
    const c = s[i];
    if (c === '"') {
      i++;
      while (i < s.length) {
        if (s[i] === "\\" && i + 1 < s.length) i += 2;
        else if (s[i] === '"') {
          i++;
          break;
        } else i++;
      }
      continue;
    }
    if (c === "'") {
      if (s[i + 1] === "\\" && i + 3 < s.length) {
        const close = s.indexOf("'", i + 2);
        if (close !== -1 && close - i <= 10) {
          i = close + 1;
          continue;
        }
      } else if (i + 2 < s.length && s[i + 2] === "'") {
        i += 3;
        continue;
      }
    }
    if (c === "{") depth++;
    else if (c === "}") {
      depth--;
      if (depth === 0) return i;
    }
    i++;
  }
  return -1;
}

/**
 * Determine whether a `{ ... }` block should expand across multiple lines.
 * Expands control-flow blocks, match blocks, statement blocks containing `;`, or long blocks.
 */
function shouldExpandBraceBlock(prefix: string, inner: string): boolean {
  const trimmedPrefix = prefix.trimEnd();
  if (inner.includes(";")) return true;
  if (inner.includes("=>")) return true;
  if (/\b(if|else|while|for|loop|match)\b[^;]*$/.test(trimmedPrefix)) return true;
  if (/=>\s*$/.test(trimmedPrefix)) return true;
  if (inner.length > 72) return true;
  return false;
}

function formatBlock(src: string, indent: number, out: string[]): void {
  const pad = "  ".repeat(indent);
  let i = 0;
  let buf = "";
  let pDepth = 0;
  let bDepth = 0;

  const flushLine = () => {
    const trimmed = buf.trim();
    if (trimmed) out.push(`${pad}${trimmed}`);
    buf = "";
  };

  while (i < src.length) {
    const c = src[i];

    // Preserve string literals verbatim
    if (c === '"') {
      const start = i;
      i++;
      while (i < src.length) {
        if (src[i] === "\\" && i + 1 < src.length) i += 2;
        else if (src[i] === '"') {
          i++;
          break;
        } else i++;
      }
      buf += src.slice(start, i);
      continue;
    }

    // Preserve char literals verbatim
    if (c === "'") {
      if (src[i + 1] === "\\" && i + 3 < src.length) {
        const close = src.indexOf("'", i + 2);
        if (close !== -1 && close - i <= 10) {
          buf += src.slice(i, close + 1);
          i = close + 1;
          continue;
        }
      } else if (i + 2 < src.length && src[i + 2] === "'") {
        buf += src.slice(i, i + 3);
        i += 3;
        continue;
      }
    }

    if (c === "(") {
      pDepth++;
      buf += c;
      i++;
      continue;
    }
    if (c === ")") {
      pDepth = Math.max(0, pDepth - 1);
      buf += c;
      i++;
      continue;
    }
    if (c === "[") {
      bDepth++;
      buf += c;
      i++;
      continue;
    }
    if (c === "]") {
      bDepth = Math.max(0, bDepth - 1);
      buf += c;
      i++;
      continue;
    }

    // Statement terminator at top level of current block
    if (c === ";" && pDepth === 0 && bDepth === 0) {
      buf += ";";
      flushLine();
      i++;
      continue;
    }

    // Match arm separator `,` inside a match block (when buffer contains `=>` at top level)
    if (c === "," && pDepth === 0 && bDepth === 0 && buf.includes("=>")) {
      buf += ",";
      flushLine();
      i++;
      continue;
    }

    // Brace block `{ ... }`
    if (c === "{") {
      const closeIdx = findMatchingBrace(src, i);
      if (closeIdx !== -1) {
        const inner = src.slice(i + 1, closeIdx).trim();
        if (shouldExpandBraceBlock(buf, inner)) {
          const head = `${buf.trimEnd()} {`.trimStart();
          out.push(`${pad}${head}`);
          buf = "";
          if (inner.length > 0) {
            formatBlock(inner, indent + 1, out);
          }
          // Peek ahead for trailing chaining (`.collect()`, `)`, `,`, `;`, ` else`)
          let j = closeIdx + 1;
          while (j < src.length && src[j] === " ") j++;
          const nextCh = src[j] ?? "";
          const restStartsElse = src.slice(j).startsWith("else");
          if (restStartsElse) {
            buf = "} ";
            i = j;
            continue;
          }
          if (nextCh === ";" || nextCh === ",") {
            out.push(`${pad}}${nextCh}`);
            i = j + 1;
            continue;
          }
          if (nextCh === ")" || nextCh === ".") {
            buf = "}";
            i = j;
            continue;
          }
          out.push(`${pad}}`);
          i = closeIdx + 1;
          continue;
        } else {
          // Keep compact inline struct / short block on same line
          buf += `{ ${inner} }`;
          i = closeIdx + 1;
          continue;
        }
      }
    }

    buf += c;
    i++;
  }

  flushLine();
}

/**
 * Pretty-print a Rust expression / multi-statement body into clean indented lines.
 * Short single-expression bodies remain a single line.
 */
export function formatRustBody(raw: string): string[] {
  const cleaned = cleanRustSpacing(raw);
  if (!cleaned) return [];
  const hasBlockOrStmt =
    cleaned.includes(";") ||
    cleaned.includes("=>") ||
    cleaned.length > 96;
  if (!hasBlockOrStmt) {
    return [cleaned];
  }
  const lines: string[] = [];
  formatBlock(cleaned, 0, lines);
  return lines.length > 0 ? lines : [cleaned];
}

/**
 * Tokenize a single formatted Rust line for syntax highlighting while keeping
 * PascalCase identifiers separate so `<SymbolText>` can make them ⌘+Clickable.
 */
export function tokenizeRustLine(line: string): RustToken[] {
  const tokens: RustToken[] = [];
  const segs = splitLiterals(line);

  for (const seg of segs) {
    if (seg.isLiteral) {
      tokens.push({ text: seg.text, kind: "string" });
      continue;
    }

    const s = seg.text;
    const re = /([a-z_][a-z0-9_]*!|\b[A-Z][A-Za-z0-9_]*\b|\b[a-z_][a-z0-9_]*\b|\b\d+(?:_\d+)*(?:\.\d+)?\b)/g;
    let last = 0;
    let m: RegExpExecArray | null;
    while ((m = re.exec(s)) !== null) {
      if (m.index > last) {
        tokens.push({ text: s.slice(last, m.index), kind: "plain" });
      }
      const word = m[0];
      if (word.endsWith("!")) {
        tokens.push({ text: word, kind: "macro" });
      } else if (word === "self" || word === "Self") {
        tokens.push({ text: word, kind: "self" });
      } else if (RUST_KEYWORDS.has(word)) {
        tokens.push({ text: word, kind: "keyword" });
      } else if (/^\d/.test(word)) {
        tokens.push({ text: word, kind: "number" });
      } else if (/^[A-Z]/.test(word)) {
        tokens.push({ text: word, kind: "ident" });
      } else {
        tokens.push({ text: word, kind: "plain" });
      }
      last = m.index + word.length;
    }
    if (last < s.length) {
      tokens.push({ text: s.slice(last), kind: "plain" });
    }
  }

  return tokens;
}
