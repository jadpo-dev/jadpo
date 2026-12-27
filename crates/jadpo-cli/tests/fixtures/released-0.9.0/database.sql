CREATE TABLE public.buyer_note (
    id uuid NOT NULL,
    crate_id uuid NOT NULL,
    words text NOT NULL,
    CONSTRAINT buyer_note_words_rules CHECK ((char_length(words) <= 200))
);
CREATE TABLE public.crate (
    id uuid NOT NULL,
    label text NOT NULL,
    price_amount bigint NOT NULL,
    price_currency character(3) NOT NULL,
    grower jsonb NOT NULL,
    tags jsonb NOT NULL,
    weight_kg numeric NOT NULL,
    picked_on date NOT NULL,
    stage text NOT NULL,
    sold_at timestamp(3) with time zone,
    CONSTRAINT crate_label_rules CHECK ((char_length(label) <= 40)),
    CONSTRAINT crate_price_amount_rules CHECK ((price_amount >= 0)),
    CONSTRAINT crate_price_currency_check CHECK ((price_currency = 'GBP'::bpchar)),
    CONSTRAINT crate_stage_rules CHECK ((stage = ANY (ARRAY['picked'::text, 'sold'::text])))
);
CREATE TABLE public.jadpo_circuit_breakers (
    connection text NOT NULL,
    state text NOT NULL,
    failures integer NOT NULL,
    opened_at timestamp(3) with time zone,
    pauses integer NOT NULL,
    probe_at timestamp(3) with time zone,
    probe_id uuid,
    probe_until timestamp(3) with time zone,
    alerted_at timestamp(3) with time zone
);
CREATE TABLE public.jadpo_deliveries (
    id uuid NOT NULL,
    outbox_id uuid NOT NULL,
    subscriber text NOT NULL,
    status text NOT NULL,
    attempts integer NOT NULL,
    next_attempt_at timestamp(3) with time zone,
    last_failure jsonb,
    last_tried_at timestamp(3) with time zone,
    retried_at timestamp(3) with time zone,
    held_for text,
    held_since timestamp(3) with time zone,
    held_ms bigint
);
CREATE TABLE public.jadpo_handled_deliveries (
    id uuid NOT NULL,
    handled_at timestamp(3) with time zone NOT NULL
);
CREATE TABLE public.jadpo_housekeeping (
    slot integer NOT NULL,
    lease_id uuid,
    lease_until timestamp(3) with time zone,
    last_cleaned_at timestamp(3) with time zone
);
CREATE TABLE public.jadpo_idempotency_keys (
    scope text NOT NULL,
    key text NOT NULL,
    request_digest text NOT NULL,
    status smallint,
    response jsonb,
    stored_at timestamp(3) with time zone NOT NULL,
    kept_until timestamp(3) with time zone NOT NULL
);
CREATE TABLE public.jadpo_migrations (
    name text NOT NULL,
    digest text NOT NULL,
    applied_at timestamp with time zone DEFAULT now() NOT NULL
);
CREATE TABLE public.jadpo_operator_actions (
    id uuid NOT NULL,
    acted_at timestamp(3) with time zone NOT NULL,
    action text NOT NULL,
    kind text NOT NULL,
    item uuid NOT NULL,
    target text NOT NULL,
    event text,
    was text NOT NULL,
    operator text NOT NULL,
    role text NOT NULL
);
CREATE TABLE public.jadpo_outbox (
    id uuid NOT NULL,
    event text NOT NULL,
    payload jsonb NOT NULL,
    emitted_at timestamp(3) with time zone NOT NULL,
    traceparent text,
    encoding smallint,
    depth integer
);
INSERT INTO public.buyer_note VALUES ('01a2b9dd-5c33-77fa-906f-675ca87d8f5e', '01a2b9dd-5c05-7499-9213-226d62290fcd', 'Gone');
INSERT INTO public.buyer_note VALUES ('01a2b9dd-97fd-7052-95e5-7e0acaf74e6f', '01a2b9dd-5c05-74c0-8c84-2fa936cf615e', 'Gone');
INSERT INTO public.crate VALUES ('01a2b9dd-5c05-7499-9213-226d62290fcd', 'Plums', 450, 'GBP', '{"away": {"unit": "metre", "value": "3000"}, "name": "Hill Farm"}', '["local", "loose"]', 2.5, '2026-08-14', 'sold', '2026-12-27 23:37:01.701+00');
INSERT INTO public.crate VALUES ('01a2b9dd-5c05-74c0-8c84-2fa936cf615e', 'Beans', 225, 'GBP', '{"away": {"unit": "metre", "value": "12000"}, "name": "Hill Farm"}', '["local", "loose"]', 2.5, '2026-08-14', 'sold', '2026-12-27 23:37:17.048+00');
INSERT INTO public.crate VALUES ('01a2b9dd-bd51-7ffd-b5d2-40684e5fd709', 'Leeks', 300, 'GBP', '{"away": {"unit": "metre", "value": "5000"}, "name": "Hill Farm"}', '["local", "loose"]', 2.5, '2026-08-14', 'sold', '2026-12-27 23:37:27.671+00');
INSERT INTO public.jadpo_deliveries VALUES ('01a2b9dd-5c05-70f3-8ee2-9eaf3e43cda8', '01a2b9dd-5c05-7eaf-a17d-1aa11d685198', 'subscriber note_each_sale', 'succeeded', 1, NULL, NULL, '2026-12-27 23:37:01.747+00', NULL, NULL, NULL, NULL);
INSERT INTO public.jadpo_deliveries VALUES ('01a2b9dd-97f8-7cf8-83ad-bad755917686', '01a2b9dd-97f8-7c29-a305-831141aed87e', 'subscriber note_each_sale', 'succeeded', 1, NULL, NULL, '2026-12-27 23:37:17.053+00', NULL, NULL, NULL, NULL);
INSERT INTO public.jadpo_deliveries VALUES ('01a2b9dd-c177-7b22-9518-9ab84a7c8a85', '01a2b9dd-c177-76a8-bf33-cee2aa637638', 'subscriber note_each_sale', 'running', 1, '2026-12-27 23:53:27.673+00', NULL, '2026-12-27 23:37:27.673+00', NULL, NULL, NULL, NULL);
INSERT INTO public.jadpo_handled_deliveries VALUES ('01a2b9dd-5c05-70f3-8ee2-9eaf3e43cda8', '2026-12-27 23:37:01.758+00');
INSERT INTO public.jadpo_handled_deliveries VALUES ('01a2b9dd-97f8-7cf8-83ad-bad755917686', '2026-12-27 23:37:17.054+00');
INSERT INTO public.jadpo_migrations VALUES ('20261227T2337_initial', '01ff06da46b6fbf2', '2026-12-27 23:37:01.548377+00');
INSERT INTO public.jadpo_outbox VALUES ('01a2b9dd-5c05-7eaf-a17d-1aa11d685198', 'type stall.CrateSold', '{"crate_id": "01a2b9dd-5c05-7499-9213-226d62290fcd"}', '2026-12-27 23:37:01.737+00', NULL, 2, 0);
INSERT INTO public.jadpo_outbox VALUES ('01a2b9dd-97f8-7c29-a305-831141aed87e', 'type stall.CrateSold', '{"crate_id": "01a2b9dd-5c05-74c0-8c84-2fa936cf615e"}', '2026-12-27 23:37:17.05+00', '00-224399360771c6c7c1d46099ca04ac6f-7c018d82a9ad1a1c-01', 2, 0);
INSERT INTO public.jadpo_outbox VALUES ('01a2b9dd-c177-76a8-bf33-cee2aa637638', 'type stall.CrateSold', '{"crate_id": "01a2b9dd-bd51-7ffd-b5d2-40684e5fd709"}', '2026-12-27 23:37:27.673+00', '00-68cdb86f20b54eb85ef59ee5cb5f70e5-2b8d278422045f03-01', 2, 0);
ALTER TABLE ONLY public.buyer_note
    ADD CONSTRAINT buyer_note_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.crate
    ADD CONSTRAINT crate_label_key UNIQUE (label);
ALTER TABLE ONLY public.crate
    ADD CONSTRAINT crate_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.jadpo_circuit_breakers
    ADD CONSTRAINT jadpo_circuit_breakers_pkey PRIMARY KEY (connection);
ALTER TABLE ONLY public.jadpo_deliveries
    ADD CONSTRAINT jadpo_deliveries_outbox_id_subscriber_key UNIQUE (outbox_id, subscriber);
ALTER TABLE ONLY public.jadpo_deliveries
    ADD CONSTRAINT jadpo_deliveries_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.jadpo_handled_deliveries
    ADD CONSTRAINT jadpo_handled_deliveries_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.jadpo_housekeeping
    ADD CONSTRAINT jadpo_housekeeping_pkey PRIMARY KEY (slot);
ALTER TABLE ONLY public.jadpo_idempotency_keys
    ADD CONSTRAINT jadpo_idempotency_keys_pkey PRIMARY KEY (scope, key);
ALTER TABLE ONLY public.jadpo_migrations
    ADD CONSTRAINT jadpo_migrations_pkey PRIMARY KEY (name);
ALTER TABLE ONLY public.jadpo_operator_actions
    ADD CONSTRAINT jadpo_operator_actions_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.jadpo_outbox
    ADD CONSTRAINT jadpo_outbox_pkey PRIMARY KEY (id);
CREATE INDEX buyer_note_crate_id_idx ON public.buyer_note USING btree (crate_id);
CREATE INDEX crate_label_sorted_idx ON public.crate USING btree (label COLLATE "C");
CREATE INDEX jadpo_deliveries_status_next_attempt_at_idx ON public.jadpo_deliveries USING btree (status, next_attempt_at);
CREATE INDEX jadpo_idempotency_keys_kept_until_idx ON public.jadpo_idempotency_keys USING btree (kept_until);
CREATE INDEX jadpo_operator_actions_item_idx ON public.jadpo_operator_actions USING btree (item);
CREATE INDEX jadpo_outbox_emitted_at_idx ON public.jadpo_outbox USING btree (emitted_at);
ALTER TABLE ONLY public.buyer_note
    ADD CONSTRAINT buyer_note_crate_id_fkey FOREIGN KEY (crate_id) REFERENCES public.crate(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.jadpo_deliveries
    ADD CONSTRAINT jadpo_deliveries_outbox_id_fkey FOREIGN KEY (outbox_id) REFERENCES public.jadpo_outbox(id) ON DELETE CASCADE;
