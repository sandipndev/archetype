import type { SourceLoc, UiPayload } from "./types";

export function extractGitRef(refStr: string | null | undefined): string | null {
  if (!refStr) return null;
  const paren = refStr.match(/\(([0-9a-fA-F]{7,40})\)\s*$/);
  if (paren) return paren[1];
  return refStr.trim();
}

export function buildGithubFileUrl(
  payload: UiPayload,
  file: string | null | undefined,
  isBase = false,
  startLine?: number,
  endLine?: number,
): string | null {
  if (!payload.github_url || !file) return null;
  const ref = isBase
    ? (payload.base_sha ?? extractGitRef(payload.base_ref))
    : (payload.head_sha ?? extractGitRef(payload.head_ref));
  if (!ref || ref === "WORKTREE") return null;
  const base = payload.github_url.replace(/\/+$/, "");
  const cleanFile = file.replace(/^\/+/, "");
  const hash =
    startLine && startLine > 0
      ? endLine && endLine > startLine
        ? `#L${startLine}-L${endLine}`
        : `#L${startLine}`
      : "";
  return `${base}/blob/${encodeURIComponent(ref)}/${cleanFile}${hash}`;
}

export function buildGithubUrl(
  payload: UiPayload,
  loc: SourceLoc | null | undefined,
  isBase = false,
): string | null {
  if (!loc) return null;
  return buildGithubFileUrl(payload, loc.file, isBase, loc.start_line, loc.end_line);
}

export function buildVscodeUrl(
  payload: UiPayload,
  loc: SourceLoc | null | undefined,
): string | null {
  if (!payload.repo_root || !loc) return null;
  const root = payload.repo_root.replace(/\/+$/, "");
  return `vscode://file${root}/${loc.file}:${loc.start_line}`;
}

export function formatLocShort(loc: SourceLoc): string {
  const base = loc.file.split("/").pop() ?? loc.file;
  return loc.end_line > loc.start_line
    ? `${base}:${loc.start_line}-${loc.end_line}`
    : `${base}:${loc.start_line}`;
}

export function rejectionAnchor(rej: string): string {
  const tail = rej.split("::").pop() ?? rej;
  const m = tail.match(/^[A-Za-z0-9_]+/);
  return m && m[0].length > 0 ? m[0] : "Err";
}

export class SourceMapIndex {
  private exact: Record<string, SourceLoc>;
  private keys: string[];

  constructor(sm: Record<string, SourceLoc> | undefined) {
    this.exact = sm ?? {};
    this.keys = Object.keys(this.exact);
  }

  get(key: string): SourceLoc | null {
    return this.exact[key] ?? null;
  }

  getByPrefix(prefix: string): SourceLoc | null {
    const direct = this.exact[prefix];
    if (direct) return direct;
    for (const k of this.keys) {
      if (k.startsWith(prefix)) return this.exact[k];
    }
    return null;
  }

  entity(crateName: string, entityName: string): SourceLoc | null {
    return this.get(`entity:${crateName}::${entityName}`);
  }

  field(crateName: string, entityName: string, fieldName: string): SourceLoc | null {
    return this.get(`field:${crateName}::${entityName}::${fieldName}`);
  }

  nested(crateName: string, entityName: string, fieldName: string): SourceLoc | null {
    return this.get(`nested:${crateName}::${entityName}::${fieldName}`);
  }

  event(crateName: string, entityName: string, variant: string): SourceLoc | null {
    return this.get(`event:${crateName}::${entityName}::${variant}`);
  }

  create(crateName: string, entityName: string, builder: string): SourceLoc | null {
    return this.get(`create:${crateName}::${entityName}::${builder}`);
  }

  createReject(
    crateName: string,
    entityName: string,
    idx: number,
    rejection: string,
  ): SourceLoc | null {
    return this.get(
      `create_reject:${crateName}::${entityName}::${idx}::${rejectionAnchor(rejection)}`,
    );
  }

  createEmit(
    crateName: string,
    entityName: string,
    idx: number,
    variant: string,
  ): SourceLoc | null {
    return this.get(`create_emit:${crateName}::${entityName}::${idx}::${variant}`);
  }

  apply(crateName: string, entityName: string, variant: string): SourceLoc | null {
    return this.get(`apply:${crateName}::${entityName}::${variant}`);
  }

  method(
    nodeKind: "cmd" | "guard" | "factory" | "query",
    crateName: string,
    entityName: string,
    fnName: string,
  ): SourceLoc | null {
    return this.get(`${nodeKind}:${crateName}::${entityName}::${fnName}`);
  }

  idem(
    nodeKind: "cmd" | "guard" | "factory",
    crateName: string,
    entityName: string,
    fnName: string,
    idx: number,
  ): SourceLoc | null {
    return this.getByPrefix(`idem:${nodeKind}:${crateName}::${entityName}::${fnName}::${idx}::`);
  }

  reject(
    nodeKind: "cmd" | "guard" | "factory",
    crateName: string,
    entityName: string,
    fnName: string,
    idx: number,
    rejection: string,
  ): SourceLoc | null {
    return this.get(
      `reject:${nodeKind}:${crateName}::${entityName}::${fnName}::${idx}::${rejectionAnchor(rejection)}`,
    );
  }

  emit(
    nodeKind: "cmd" | "guard" | "factory",
    crateName: string,
    entityName: string,
    fnName: string,
    idx: number,
    variant: string,
  ): SourceLoc | null {
    return this.get(`emit:${nodeKind}:${crateName}::${entityName}::${fnName}::${idx}::${variant}`);
  }

  ord(crateName: string, entityName: string): SourceLoc | null {
    return this.get(`ord:${crateName}::${entityName}::cmp`);
  }

  usedBy(crateName: string, entityName: string, idx: number): SourceLoc | null {
    return this.getByPrefix(`used_by:${crateName}::${entityName}::${idx}::`);
  }

  publishes(
    crateName: string,
    entityName: string,
    idx: number,
    targetEvent: string,
    sourceEvent: string,
  ): SourceLoc | null {
    const anchor = targetEvent.split("::").pop() ?? sourceEvent;
    return this.get(`publishes:${crateName}::${entityName}::${idx}::${anchor}`);
  }

  repo(crateName: string, entityName: string, repoName: string): SourceLoc | null {
    return this.get(`repo:${crateName}::${entityName}::${repoName}`);
  }

  col(crateName: string, entityName: string, colName: string): SourceLoc | null {
    return this.get(`col:${crateName}::${entityName}::${colName}`);
  }

  repoFn(crateName: string, entityName: string, fnName: string): SourceLoc | null {
    return this.get(`repo_fn:${crateName}::${entityName}::${fnName}`);
  }

  value(crateName: string, valueName: string): SourceLoc | null {
    return this.get(`value:${crateName}::${valueName}`);
  }

  valueMethod(
    nodeKind: "vcreate" | "vcmd" | "vassert" | "vfn",
    crateName: string,
    valueName: string,
    fnName: string,
  ): SourceLoc | null {
    return this.get(`${nodeKind}:${crateName}::${valueName}::${fnName}`);
  }

  valueReject(
    nodeKind: "vcreate" | "vcmd" | "vassert" | "vfn",
    crateName: string,
    valueName: string,
    fnName: string,
    idx: number,
    rejection: string,
  ): SourceLoc | null {
    return this.get(
      `vreject:${nodeKind}:${crateName}::${valueName}::${fnName}::${idx}::${rejectionAnchor(rejection)}`,
    );
  }

  valueOrd(crateName: string, valueName: string): SourceLoc | null {
    return this.get(`vord:${crateName}::${valueName}::cmp`);
  }

  service(crateName: string, serviceName: string): SourceLoc | null {
    return this.get(`service:${crateName}::${serviceName}`);
  }

  serviceMethod(
    nodeKind: "svc_op" | "svc_query",
    crateName: string,
    serviceName: string,
    fnName: string,
  ): SourceLoc | null {
    return this.get(`${nodeKind}:${crateName}::${serviceName}::${fnName}`);
  }

  effect(crateName: string, effectName: string): SourceLoc | null {
    return this.get(`effect:${crateName}::${effectName}`);
  }

  effectHost(crateName: string, effectName: string): SourceLoc | null {
    return this.get(`effect_host:${crateName}::${effectName}`);
  }

  trigger(crateName: string, effectName: string, triggerStruct: string): SourceLoc | null {
    return this.get(`trigger:${crateName}::${effectName}::${triggerStruct}`);
  }

  plan(planName: string): SourceLoc | null {
    return this.get(`plan::${planName}`);
  }

  entrypoint(crateName: string, name: string): SourceLoc | null {
    return this.get(`entrypoint:${crateName}::${name}`);
  }

  ledgerTemplate(crateName: string, code: string): SourceLoc | null {
    return this.get(`ledger_tpl:${crateName}::${code}`);
  }

  velocityLimit(crateName: string, name: string): SourceLoc | null {
    return this.get(`velocity:${crateName}::${name}`);
  }

  table(tableName: string): SourceLoc | null {
    return this.get(`table::${tableName}`);
  }

  index(tableName: string, idxName: string): SourceLoc | null {
    return this.get(`index:${tableName}::${idxName}`);
  }

  sqlEnum(enumName: string): SourceLoc | null {
    return this.get(`sql_enum::${enumName}`);
  }

  sqlObj(kind: string, name: string): SourceLoc | null {
    return this.get(`sql_obj:${kind}::${name}`);
  }
}
