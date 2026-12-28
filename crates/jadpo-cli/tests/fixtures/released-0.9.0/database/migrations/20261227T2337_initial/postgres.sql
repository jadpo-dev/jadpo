-- 20261227T2337_initial: written by `jadpo migrate new` from the snapshots; never edit it by hand.

-- store: main
CREATE TABLE "buyer_note" (
    "id" uuid NOT NULL,
    "crate_id" uuid NOT NULL,
    "words" text NOT NULL,
    CONSTRAINT "buyer_note_pkey" PRIMARY KEY ("id")
);
CREATE TABLE "crate" (
    "id" uuid NOT NULL,
    "label" text NOT NULL,
    "price_amount" bigint NOT NULL,
    "price_currency" char(3) NOT NULL,
    "grower" jsonb NOT NULL,
    "tags" jsonb NOT NULL,
    "weight_kg" numeric NOT NULL,
    "picked_on" date NOT NULL,
    "stage" text NOT NULL,
    "sold_at" timestamptz(3),
    CONSTRAINT "crate_pkey" PRIMARY KEY ("id")
);
CREATE TABLE "jadpo_circuit_breakers" (
    "connection" text NOT NULL,
    "state" text NOT NULL,
    "failures" integer NOT NULL,
    "opened_at" timestamptz(3),
    "pauses" integer NOT NULL,
    "probe_at" timestamptz(3),
    "probe_id" uuid,
    "probe_until" timestamptz(3),
    "alerted_at" timestamptz(3),
    CONSTRAINT "jadpo_circuit_breakers_pkey" PRIMARY KEY ("connection")
);
CREATE TABLE "jadpo_deliveries" (
    "id" uuid NOT NULL,
    "outbox_id" uuid NOT NULL,
    "subscriber" text NOT NULL,
    "status" text NOT NULL,
    "attempts" integer NOT NULL,
    "next_attempt_at" timestamptz(3),
    "last_failure" jsonb,
    "last_tried_at" timestamptz(3),
    "retried_at" timestamptz(3),
    "held_for" text,
    "held_since" timestamptz(3),
    "held_ms" bigint,
    CONSTRAINT "jadpo_deliveries_pkey" PRIMARY KEY ("id")
);
CREATE TABLE "jadpo_handled_deliveries" (
    "id" uuid NOT NULL,
    "handled_at" timestamptz(3) NOT NULL,
    CONSTRAINT "jadpo_handled_deliveries_pkey" PRIMARY KEY ("id")
);
CREATE TABLE "jadpo_housekeeping" (
    "slot" integer NOT NULL,
    "lease_id" uuid,
    "lease_until" timestamptz(3),
    "last_cleaned_at" timestamptz(3),
    CONSTRAINT "jadpo_housekeeping_pkey" PRIMARY KEY ("slot")
);
CREATE TABLE "jadpo_idempotency_keys" (
    "scope" text NOT NULL,
    "key" text NOT NULL,
    "request_digest" text NOT NULL,
    "status" smallint,
    "response" jsonb,
    "stored_at" timestamptz(3) NOT NULL,
    "kept_until" timestamptz(3) NOT NULL,
    CONSTRAINT "jadpo_idempotency_keys_pkey" PRIMARY KEY ("scope", "key")
);
CREATE TABLE "jadpo_operator_actions" (
    "id" uuid NOT NULL,
    "acted_at" timestamptz(3) NOT NULL,
    "action" text NOT NULL,
    "kind" text NOT NULL,
    "item" uuid NOT NULL,
    "target" text NOT NULL,
    "event" text,
    "was" text NOT NULL,
    "operator" text NOT NULL,
    "role" text NOT NULL,
    CONSTRAINT "jadpo_operator_actions_pkey" PRIMARY KEY ("id")
);
CREATE TABLE "jadpo_outbox" (
    "id" uuid NOT NULL,
    "event" text NOT NULL,
    "payload" jsonb NOT NULL,
    "emitted_at" timestamptz(3) NOT NULL,
    "traceparent" text,
    "encoding" smallint,
    "depth" integer,
    CONSTRAINT "jadpo_outbox_pkey" PRIMARY KEY ("id")
);
ALTER TABLE "buyer_note" ADD CONSTRAINT "buyer_note_words_rules" CHECK (char_length("words") <= 200);
ALTER TABLE "crate" ADD CONSTRAINT "crate_label_key" UNIQUE ("label");
ALTER TABLE "crate" ADD CONSTRAINT "crate_label_rules" CHECK (char_length("label") <= 40);
ALTER TABLE "crate" ADD CONSTRAINT "crate_price_amount_rules" CHECK ("price_amount" >= 0);
ALTER TABLE "crate" ADD CONSTRAINT "crate_price_currency_check" CHECK ("price_currency" = 'GBP');
ALTER TABLE "crate" ADD CONSTRAINT "crate_stage_rules" CHECK ("stage" IN ('picked', 'sold'));
ALTER TABLE "jadpo_deliveries" ADD CONSTRAINT "jadpo_deliveries_outbox_id_subscriber_key" UNIQUE ("outbox_id", "subscriber");
ALTER TABLE "buyer_note" ADD CONSTRAINT "buyer_note_crate_id_fkey" FOREIGN KEY ("crate_id") REFERENCES "crate" ("id") ON DELETE CASCADE;
ALTER TABLE "jadpo_deliveries" ADD CONSTRAINT "jadpo_deliveries_outbox_id_fkey" FOREIGN KEY ("outbox_id") REFERENCES "jadpo_outbox" ("id") ON DELETE CASCADE;
CREATE INDEX "buyer_note_crate_id_idx" ON "buyer_note" ("crate_id");
CREATE INDEX "crate_label_sorted_idx" ON "crate" ("label" COLLATE "C");
CREATE INDEX "jadpo_deliveries_status_next_attempt_at_idx" ON "jadpo_deliveries" ("status", "next_attempt_at");
CREATE INDEX "jadpo_idempotency_keys_kept_until_idx" ON "jadpo_idempotency_keys" ("kept_until");
CREATE INDEX "jadpo_operator_actions_item_idx" ON "jadpo_operator_actions" ("item");
CREATE INDEX "jadpo_outbox_emitted_at_idx" ON "jadpo_outbox" ("emitted_at");
