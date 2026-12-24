// Minimal ambient declarations for Cloudflare Workers R2 and D1 bindings.
// Used when @cloudflare/workers-types is not installed locally.

interface R2PutOptions {
  customMetadata?: Record<string, string>;
}

interface R2ObjectBody {
  readonly body: ReadableStream<Uint8Array>;
  arrayBuffer(): Promise<ArrayBuffer>;
}

interface R2Bucket {
  get(key: string): Promise<R2ObjectBody | null>;
  put(
    key: string,
    value: ArrayBuffer | ArrayBufferView | ReadableStream<Uint8Array> | string | null,
    options?: R2PutOptions,
  ): Promise<unknown>;
  delete(keys: string | string[]): Promise<void>;
}

interface D1Meta {
  changes?: number;
}

interface D1Result<T = Record<string, unknown>> {
  results: T[];
  success: boolean;
  meta: D1Meta;
}

interface D1PreparedStatement {
  bind(...values: unknown[]): D1PreparedStatement;
  first<T = Record<string, unknown>>(): Promise<T | null>;
  run<T = Record<string, unknown>>(): Promise<D1Result<T>>;
  all<T = Record<string, unknown>>(): Promise<D1Result<T>>;
}

interface D1Database {
  prepare(query: string): D1PreparedStatement;
}
