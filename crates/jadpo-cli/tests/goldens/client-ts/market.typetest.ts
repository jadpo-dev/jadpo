// The market client's types: brands, tagged enums, required options and
// streams. `tsc -p .` here fails if an `@ts-expect-error` line compiles.

import {
  apiToken,
  createClient,
  decimal,
  largeInt,
  type FileUpload,
  type StallKind,
  type StallView,
} from "./market/index.js";

const api = createClient({
  baseUrl: "https://market.example/",
  signIn: apiToken({ get: () => null, set: () => {} }),
});

export async function brands(view: StallView) {
  // @ts-expect-error: a price is a Decimal, made by `decimal`, not a number.
  void api.stalls.create({ input: { name: "Cheese", price: 7.5, kind: "food" } });
  // @ts-expect-error: nor plain text.
  void api.stalls.create({ input: { name: "Cheese", price: "7.50", kind: "food" } });
  void api.stalls.create({ input: { name: "Cheese", price: decimal("7.50"), kind: "food" } });
  // @ts-expect-error: a large Int isn't a number.
  const stock: number = view.stock;
  void stock;
  void largeInt("90000000000000000");
  // @ts-expect-error: an upload's token comes from `uploadFile`.
  void api.stalls.put_sheet({ params: { stall_id: view.id }, input: { sheet: "upl_1" } });
}

export function kinds(kind: StallKind): string {
  if (typeof kind === "string") return kind;
  // A kind with fields is told apart by its `tag`.
  const until: string = kind.until;
  // @ts-expect-error: there is no `pop_up` field, only the tag.
  void kind.pop_up;
  return until;
}

export async function options(id: string) {
  // @ts-expect-error: closing a stall needs the passkey's confirmation.
  void api.stalls.post_close({ params: { stall_id: id } });
  void api.stalls.post_close({ params: { stall_id: id }, confirmation: "eyJ9" });
}

export async function uploads(file: Blob) {
  const slot = await api.stalls.post_sheet_slot();
  if (!slot.ok) return;
  const sent = await api.uploadFile(slot.value, file);
  if (!sent.ok) return;
  const upload: FileUpload = sent.value;
  void api.stalls.put_sheet({ params: { stall_id: "s" }, input: { sheet: upload } });
}

export async function streams() {
  const answer = await api.questions.create({ input: { question: "When?" } });
  if (!answer.ok) {
    // @ts-expect-error: asking never fails with `price_too_low`.
    if (answer.failure.code === "price_too_low") return;
    return;
  }
  for await (const event of answer.value) {
    if (event.type === "piece") void event.text;
    else if (event.type === "error") void event.failure.code;
    // @ts-expect-error: a `done` event has no text.
    else void event.text;
  }
  answer.value.abort();
}

export async function sockets(view: StallView) {
  const live = api.stalls.get_live(
    { params: { stall_id: view.id } },
    { onMessage: (message) => void message.stock },
  );
  const counted = await live.send({ stock: view.stock });
  if (counted.ok) void counted.value.stock;
  // @ts-expect-error: a count is a stock, not text.
  void live.send({ stock: true });
  live.close();
}
