// The error every call fails with.

/** A failed call. `kind` is the protocol's error kind (`forbidden`, `ref_stale`, `not_actionable`…). */
export class PurowserError extends Error {
  readonly kind: string;
  readonly data: Record<string, unknown>;
  constructor(kind: string, message: string, data: Record<string, unknown> = {}) {
    super(`${kind}: ${message}`);
    this.name = "PurowserError";
    this.kind = kind;
    this.data = data;
  }
  get reason(): string | undefined {
    return this.data.reason as string | undefined;
  }
}
