// Jadpo's client runtime, protocol 1: the types every client `jadpo client
// ts` writes shares. Don't edit: `jadpo client ts` writes it again.

export declare const protocol: 1;

/** A call's answer: its value, or the failure it ended with. Only createClient() throws. */
export type Result<T, F> =
  | { readonly ok: true; readonly value: T }
  | { readonly ok: false; readonly failure: F };

declare const brand: unique symbol;

/** A decimal number, sent as text so no digit is lost: `"12.50"`. Make one with `decimal()`. */
export type Decimal = string & { readonly [brand]: "Decimal" };

/** A whole number too large for a JavaScript number, sent as text. Make one with `largeInt()`. */
export type LargeInt = string & { readonly [brand]: "LargeInt" };

/** Where the next page of `Route` starts: only that route's own `next` fills it. */
export type PageCursor<Route extends string = string> = string & {
  readonly [brand]: `PageCursor ${Route}`;
};

/** A file sent to an upload slot: only `uploadFile()` makes one. */
export type FileUpload = string & { readonly [brand]: "FileUpload" };

/** One page of a list, and where the next one starts, or `null` after the last. */
export interface Page<T, Route extends string = string> {
  items: T[];
  next: PageCursor<Route> | null;
}

/** The API wasn't reached, or the request was stopped. */
export interface NetworkFailure {
  code: "network";
  message: string;
  /** Whether the call's own signal stopped it. */
  aborted: boolean;
  cause: unknown;
}

/**
 * An answer this client can't read: a code a newer server added, or a page
 * a proxy sent in place of the API's. `status` is 0 when nothing was sent.
 */
export interface UnexpectedFailure {
  code: "unexpected";
  message: string;
  status: number;
  /** The start of what came back. */
  body: string;
}

/** What every call takes. */
export interface CallOptions {
  /** Stops the call; a stopped call ends with a `network` failure. */
  signal?: AbortSignal;
}

/** What a write takes. */
export interface WriteOptions extends CallOptions {
  /**
   * The Idempotency-Key, when the caller keeps its own: an offline queue
   * sends the same key each time it tries. Otherwise each call makes one,
   * and its retries reuse it.
   */
  idempotencyKey?: string;
}

type Arguments<A> = {} extends A ? [args?: A] : [args: A];

/** One route. */
export interface Call<A, T, F> {
  (...args: Arguments<A>): Promise<Result<T, F>>;
}

/** A route that answers a page at a time. */
export interface PagedCall<A, T, Route extends string, F> extends Call<A, Page<T, Route>, F> {
  /** Each page in turn from the one `input` starts at, ending after the last or a failure. */
  pages(...args: Arguments<A>): AsyncIterableIterator<Result<Page<T, Route>, F>>;
}

/** A route that sends raw bytes. */
export interface Bytes {
  contentType: string;
  bytes: Uint8Array;
}

/** One event of a model's answer, as it is written. */
export type StreamEvent<F> =
  | { type: "piece"; text: string }
  | { type: "done" }
  | { type: "error"; failure: F | NetworkFailure | UnexpectedFailure };

/** A model's answer: its events in order, ending with `done` or `error`. */
export interface AiStream<F> extends AsyncIterable<StreamEvent<F>> {
  /** Stops reading, which stops the model. Leaving a `for await` early does too. */
  abort(): void;
}

/** Where to send a file, as a route gives it. */
export interface UploadSlot {
  token: string;
  max_size: number;
  url?: string;
  part_size?: number;
  parts_url?: string;
}

/** A refusal from an upload address. */
export interface UploadRefused {
  code:
    | "link_invalid"
    | "link_expired"
    | "file_too_large"
    | "file_type_refused"
    | "content_encoding_refused"
    | "upload_already_sent"
    | "storage_full"
    | "rate_limited"
    | "internal_fault";
  message: string;
  request_id: string;
  status: number;
}

export type UploadFailure = UploadRefused | NetworkFailure | UnexpectedFailure;

export interface UploadOptions extends CallOptions {
  /** Called as the file goes: bytes sent so far, of the whole. */
  onProgress?(sent: number, total: number): void;
}

/** Signing in with the browser session's cookie, and its CSRF token on writes. */
export interface BrowserSession {
  readonly kind: "browser_session";
}

/** Where an API token is kept: read before each call, written when the API renews it. */
export interface TokenStore {
  get(): string | null | undefined | Promise<string | null | undefined>;
  set(token: string): void | Promise<void>;
}

/** Signing in with an API token, sent as `Authorization: Bearer`. */
export interface ApiToken {
  readonly kind: "api_token";
  readonly store: TokenStore;
}

export type SignInMode = BrowserSession | ApiToken;

/** A 401: the caller isn't signed in, or no longer is. */
export interface SignedOut {
  code: string;
  message: string;
  status: number;
}

export interface ClientOptions {
  /** The API's address, such as `"https://api.example.com"`. */
  baseUrl: string | URL;
  /** How the caller signs in: one way per client. Leave it out for routes anyone may call. */
  signIn?: SignInMode;
  /** Called with every 401, which the call also ends with. */
  onSignedOut?(failure: SignedOut): void;
  /** The fetch to send with: Tauri's HTTP plugin, expo/fetch. */
  fetch?: typeof fetch;
  /** Makes each Idempotency-Key; `crypto.randomUUID` unless given. */
  createKey?(): string;
  /** How many times a call that can safely go again is retried: 2 unless given. */
  retries?: number;
  /** The WebSocket a typed socket opens with: the platform's unless given. */
  WebSocket?: unknown;
}

/** How a typed socket closed, and whether it opens again. */
export interface SocketClosed {
  code: number;
  reason: string;
  /** `false` once it was closed, or closed with 1008: the caller may no longer hold it. */
  reconnecting: boolean;
}

/** What a typed socket calls as it runs. */
export interface SocketHandlers<M> {
  /** Each message of the route's channel, and its own id. */
  onMessage?(message: M, id: string): void;
  onOpen?(): void;
  onClose?(closed: SocketClosed): void;
}

/** A message's failure, as the socket sends it back: the failure envelope. */
export interface SocketFailure {
  code: string;
  message: string;
  request_id?: string;
  details?: unknown;
}

/** An open socket: it pings, and opens again after it drops. */
export interface Socket<I, O> {
  readonly open: boolean;
  /** Sends one message and resolves with its reply. A message sent while it is opening goes once it opens. */
  send(input: I, options?: { id?: string }): Promise<Result<O, SocketFailure | NetworkFailure>>;
  /** Closes it with 1000, for good. */
  close(): void;
}

/** A `WEBSOCKET` route of the API. */
export interface SocketCall<A, I, O, M> {
  (args: A, handlers?: SocketHandlers<M>): Socket<I, O>;
}

export declare function browserSession(): BrowserSession;
export declare function apiToken(store: TokenStore): ApiToken;
export declare function decimal(text: string): Decimal;
export declare function largeInt(text: string): LargeInt;

/** The words a `failures/<locale>.json` file has for a failure, formatted for `locale`. */
export interface FailureWording {
  [code: string]: { text: string; formats: { [placeholder: string]: string } };
}
export declare function wordFailure(
  failure: { code: string; message: string; details?: unknown },
  wording: FailureWording,
  locale?: string,
): string;
