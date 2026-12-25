-- 20261224T1745_count_dropped_partitions: written by `jadpo migrate new` from the snapshots; never edit it by hand.

-- store: main
ALTER TABLE "jadpo_schedule_runs" ADD COLUMN "partitions" integer;
ALTER TABLE "gardener" ADD CONSTRAINT "gardener_name_rules" CHECK (char_length("name") >= 1 AND char_length("name") <= 80) NOT VALID;
ALTER TABLE "invoice" ADD CONSTRAINT "invoice_amount_amount_rules" CHECK ("amount_amount" >= 0 AND "amount_amount" <= 1000000) NOT VALID;
ALTER TABLE "officer" ADD CONSTRAINT "officer_role_rules" CHECK ("role" IN ('secretary', 'treasurer')) NOT VALID;
ALTER TABLE "plot" ADD CONSTRAINT "plot_number_rules" CHECK ("number" >= 1 AND "number" <= 999) NOT VALID;
ALTER TABLE "plot" ADD CONSTRAINT "plot_plot_holder_rules" CHECK (char_length("plot_holder") >= 1 AND char_length("plot_holder") <= 80) NOT VALID;
ALTER TABLE "plot" ADD CONSTRAINT "plot_rent_amount_rules" CHECK ("rent_amount" >= 0 AND "rent_amount" <= 1000000) NOT VALID;
ALTER TABLE "rent_round" ADD CONSTRAINT "rent_round_charge_year_rules" CHECK ("charge_year" >= 2000 AND "charge_year" <= 2200) NOT VALID;
ALTER TABLE "society" ADD CONSTRAINT "society_name_rules" CHECK (char_length("name") >= 1 AND char_length("name") <= 80) NOT VALID;
-- step: check every stored value keeps its field's rules, locking out neither reads nor writes
-- breaks Gardener.name: `min_length: 1`, `max_length: 80`
SELECT count(*) FROM "gardener" WHERE NOT (char_length("name") >= 1 AND char_length("name") <= 80);
ALTER TABLE "gardener" VALIDATE CONSTRAINT "gardener_name_rules";
-- breaks Invoice.amount: `min: 0`, `max: 1000000`
SELECT count(*) FROM "invoice" WHERE NOT ("amount_amount" >= 0 AND "amount_amount" <= 1000000);
ALTER TABLE "invoice" VALIDATE CONSTRAINT "invoice_amount_amount_rules";
-- breaks Officer.role: `secretary` or `treasurer`
SELECT count(*) FROM "officer" WHERE NOT ("role" IN ('secretary', 'treasurer'));
ALTER TABLE "officer" VALIDATE CONSTRAINT "officer_role_rules";
-- breaks Plot.number: `min: 1`, `max: 999`
SELECT count(*) FROM "plot" WHERE NOT ("number" >= 1 AND "number" <= 999);
ALTER TABLE "plot" VALIDATE CONSTRAINT "plot_number_rules";
-- breaks Plot.plot_holder: `min_length: 1`, `max_length: 80`
SELECT count(*) FROM "plot" WHERE NOT (char_length("plot_holder") >= 1 AND char_length("plot_holder") <= 80);
ALTER TABLE "plot" VALIDATE CONSTRAINT "plot_plot_holder_rules";
-- breaks Plot.rent: `min: 0`, `max: 1000000`
SELECT count(*) FROM "plot" WHERE NOT ("rent_amount" >= 0 AND "rent_amount" <= 1000000);
ALTER TABLE "plot" VALIDATE CONSTRAINT "plot_rent_amount_rules";
-- breaks RentRound.charge_year: `min: 2000`, `max: 2200`
SELECT count(*) FROM "rent_round" WHERE NOT ("charge_year" >= 2000 AND "charge_year" <= 2200);
ALTER TABLE "rent_round" VALIDATE CONSTRAINT "rent_round_charge_year_rules";
-- breaks Society.name: `min_length: 1`, `max_length: 80`
SELECT count(*) FROM "society" WHERE NOT (char_length("name") >= 1 AND char_length("name") <= 80);
ALTER TABLE "society" VALIDATE CONSTRAINT "society_name_rules";
