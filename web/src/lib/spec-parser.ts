export interface OutlineItem {
  line: number;
  label: string;
  kind:
    | "section"
    | "entity"
    | "event"
    | "command"
    | "query"
    | "op"
    | "table"
    | "stage"
    | "type"
    | "accounts"
    | "crate";
  depth: number;
}

export interface HighlightToken {
  text: string;
  color?: string;
  bold?: boolean;
  italic?: boolean;
}

const TOP_DECL_RE =
  /^(entity|value|service|sync|async|sweep|job|subscription|trigger|plan|public_events|table|accounts|template|type|enum|input|mutation|query|op|command|create|layer|crate|event)\b/;

const SECTION_HEADER_RE =
  /^(data|events|apply|transitions(?:\s*\([^)]*\))?|commands|queries|invariants|guards|deps|host|sig|rejects|consts|stages|run|consumed_by|produced_by|repo_queries|projections|fields|variants|rules|callers):/;

export function extractOutline(content: string): OutlineItem[] {
  const items: OutlineItem[] = [];
  const lines = content.split("\n");

  let activeSection = "";

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNum = i + 1;
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;

    const indent = line.length - line.trimStart().length;

    if (indent === 0) {
      const secMatch = trimmed.match(SECTION_HEADER_RE);
      if (secMatch) {
        activeSection = secMatch[1].split("(")[0].trim();
        items.push({
          line: lineNum,
          label: secMatch[1],
          kind: "section",
          depth: 0,
        });
        continue;
      }

      const declMatch = trimmed.match(
        /^(entity|value|service|sync|async|sweep|job|subscription|trigger|plan|public_events|table|accounts|template|type|enum|input|op|query|command|create|event|layer)\s+([A-Za-z0-9_:.-]+)/,
      );
      if (declMatch) {
        const kw = declMatch[1];
        const name = declMatch[2].replace(/:$/, "");
        activeSection = kw;
        const kind: OutlineItem["kind"] =
          kw === "table"
            ? "table"
            : kw === "op"
              ? "op"
              : kw === "query"
                ? "query"
                : kw === "command" || kw === "create"
                  ? "command"
                  : kw === "event"
                    ? "event"
                    : kw === "accounts" || kw === "template"
                      ? "accounts"
                      : kw === "type" || kw === "enum" || kw === "input"
                        ? "type"
                        : kw === "layer"
                          ? "crate"
                          : "entity";
        items.push({ line: lineNum, label: `${kw} ${name}`, kind, depth: 0 });
      }
      continue;
    }

    if (indent === 2) {
      if (activeSection === "events") {
        const evMatch = trimmed.match(/^([A-Z][A-Za-z0-9_]*)/);
        if (evMatch) {
          items.push({ line: lineNum, label: evMatch[1], kind: "event", depth: 1 });
        }
      } else if (activeSection === "stages") {
        const stMatch = trimmed.match(/^stage\s+(\[[^\]]+\])(?:\s+authz:\s*([^(]+))?/);
        if (stMatch) {
          items.push({
            line: lineNum,
            label: stMatch[2] ? `stage ${stMatch[1]} ${stMatch[2].trim()}` : `stage ${stMatch[1]}`,
            kind: "stage",
            depth: 1,
          });
        }
      } else if (activeSection === "commands" || activeSection === "queries") {
        const fnMatch = trimmed.match(/^(?:fn\s+|pub\s+)?([a-z_][A-Za-z0-9_]*)\s*\(/);
        if (fnMatch) {
          items.push({
            line: lineNum,
            label: `${fnMatch[1]}()`,
            kind: activeSection === "commands" ? "command" : "query",
            depth: 1,
          });
        }
      } else if (activeSection === "layer") {
        const crMatch = trimmed.match(/^crate\s+([A-Za-z0-9_-]+)/);
        if (crMatch) {
          items.push({ line: lineNum, label: crMatch[1], kind: "crate", depth: 1 });
        }
      }
    }
  }

  return items;
}

const TOKEN_RE =
  /(#.*$)|("(?:[^"\\]|\\.)*")|(\[[^\]]+\])|(--\([^)]*\)-->|-->|->|=>|::)|(\b(?:entity|value|service|sync|async|sweep|job|subscription|trigger|plan|public_events|table|col|index|unique|constraint|accounts|template|type|enum|input|op|query|command|create|event|stage|layer|crate|nested|if|else|return|match|for|let|computes|call|refuse|idempotent|emits|mutates|authz|host|sig|rejects|consts|deps|framework|consumed_by|produced_by|PRIMARY KEY|NOT NULL|REFERENCES|DESC|ASC)\b)|(\b(?:UUID|TEXT|INT|BIGINT|BOOL|TIMESTAMPTZ|DATE|JSONB|NUMERIC|Option|Result|Vec|Arc|NonZero|DateTime|Utc|String|bool|u8|u16|u32|u64|usize|i32|i64|f64)\b)|(\b[A-Z][A-Za-z0-9_]*\b)|(\b\d+(?:\.\d+)?\b)/gm;

export function tokenizeSpecLine(line: string): HighlightToken[] {
  if (!line) return [{ text: " " }];

  const trimmed = line.trimStart();
  const leadingSpaces = line.slice(0, line.length - trimmed.length);

  if (trimmed.startsWith("#")) {
    return [{ text: line, color: "var(--tok-comment)", italic: true }];
  }

  // Section header like `data:`, `events:`, `apply:`, `transitions (partial):`
  if (leadingSpaces.length === 0 && SECTION_HEADER_RE.test(trimmed)) {
    const colonIdx = trimmed.indexOf(":");
    const head = trimmed.slice(0, colonIdx + 1);
    const rest = trimmed.slice(colonIdx + 1);
    const out: HighlightToken[] = [
      { text: head, color: "var(--tok-control)", bold: true },
    ];
    if (rest) {
      out.push(...tokenizeFragment(rest));
    }
    return out;
  }

  // Top-level declaration highlight
  if (leadingSpaces.length === 0 && TOP_DECL_RE.test(trimmed)) {
    return tokenizeFragment(line, true);
  }

  return tokenizeFragment(line, false);
}

function tokenizeFragment(text: string, isDeclLine = false): HighlightToken[] {
  const tokens: HighlightToken[] = [];
  let lastIndex = 0;

  TOKEN_RE.lastIndex = 0;
  let match: RegExpExecArray | null;
  let seenFirstDeclIdent = false;

  while ((match = TOKEN_RE.exec(text)) !== null) {
    if (match.index > lastIndex) {
      tokens.push({ text: text.slice(lastIndex, match.index) });
    }

    const [
      full,
      comment,
      str,
      bracket,
      arrow,
      keyword,
      builtinType,
      pascalIdent,
      num,
    ] = match;

    if (comment) {
      tokens.push({ text: comment, color: "var(--tok-comment)", italic: true });
    } else if (str) {
      tokens.push({ text: str, color: "var(--tok-string)" });
    } else if (bracket) {
      const inner = bracket.slice(1, -1);
      const isDanger =
        inner.includes("mutable") ||
        inner.includes("with_io") ||
        inner.includes("write");
      tokens.push({
        text: bracket,
        color: isDanger ? "var(--tok-tag)" : "var(--tok-var)",
      });
    } else if (arrow) {
      tokens.push({ text: arrow, color: "var(--tok-control)" });
    } else if (keyword) {
      const isControl =
        keyword === "if" ||
        keyword === "else" ||
        keyword === "return" ||
        keyword === "match" ||
        keyword === "for" ||
        keyword === "refuse" ||
        keyword === "emits" ||
        keyword === "rejects" ||
        keyword === "idempotent";
      tokens.push({
        text: keyword,
        color: isControl ? "var(--tok-control)" : "var(--tok-keyword)",
        bold: isDeclLine && match.index === 0,
      });
    } else if (builtinType) {
      tokens.push({ text: builtinType, color: "var(--tok-type)" });
    } else if (pascalIdent) {
      const bold = isDeclLine && !seenFirstDeclIdent;
      seenFirstDeclIdent = true;
      tokens.push({ text: pascalIdent, color: "var(--tok-type)", bold });
    } else if (num) {
      tokens.push({ text: num, color: "var(--tok-number)" });
    } else {
      tokens.push({ text: full });
    }

    lastIndex = match.index + full.length;
  }

  if (lastIndex < text.length) {
    tokens.push({ text: text.slice(lastIndex) });
  }

  return tokens;
}

/**
 * Given a caller string from `reverse_edges` like:
 *   `[service] core-access::AccessService::create_user -> create()`
 *   `[effect] core-eod::EodProcessManager`
 * attempts to resolve it to a `.spec` path present in `allFiles`.
 */
export function resolveCallerToSpecPath(
  caller: string,
  allFilesSet: Set<string>,
): string | null {
  const m = caller.match(/^\[([a-z]+)\]\s+([a-z0-9_-]+)::([A-Za-z0-9_]+)/);
  if (!m) return null;
  const [, kind, crateName, symName] = m;

  const candidates: string[] = [];
  if (kind === "service") {
    candidates.push(`services/${crateName}/${symName}.spec`);
  } else if (kind === "effect") {
    candidates.push(
      `effects/${crateName}/${symName}.spec`,
      `jobs/${crateName}/${symName}.spec`,
    );
  } else if (kind === "job" || kind === "sweep") {
    candidates.push(`jobs/${crateName}/${symName}.spec`);
  } else if (kind === "entity") {
    candidates.push(`entities/${crateName}/${symName}.spec`);
  } else {
    candidates.push(
      `services/${crateName}/${symName}.spec`,
      `effects/${crateName}/${symName}.spec`,
      `jobs/${crateName}/${symName}.spec`,
      `entities/${crateName}/${symName}.spec`,
      `graphql/${crateName}/${symName}.spec`,
    );
  }

  for (const c of candidates) {
    if (allFilesSet.has(c)) return c;
  }
  return null;
}
