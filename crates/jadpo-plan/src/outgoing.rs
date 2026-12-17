//! The addresses customers register for outgoing webhooks (area 16,
//! "Outgoing webhooks"; chunks C1b and C1c): each entity whose
//! `webhooks:` lists events as `jadpo-std`'s [`WebhooksPlan`], its generated operations'
//! statements limited by the entity's grants as a service's keys are, and
//! what each delivery reads.

use jadpo_check::policy::Effect;
use jadpo_db::{Db, Project};
use jadpo_sql::outgoing as statements;
use jadpo_std::outgoing::WebhooksPlan;

use crate::queries::Planner;

impl Planner<'_> {
    /// The plan of each entity whose records register addresses, in name
    /// order; none when none does.
    pub(crate) fn webhooks(&self, db: &dyn Db, project: Project) -> Vec<WebhooksPlan> {
        jadpo_check::outgoing::webhooks(db, project)
            .entities
            .iter()
            .filter_map(|found| self.webhooks_of(&found.entity))
            .collect()
    }

    /// The plan of the entity called `name`, whose records register
    /// addresses.
    fn webhooks_of(&self, name: &str) -> Option<WebhooksPlan> {
        let entity = self.model.entity(name)?;
        let store = entity.store.clone()?;
        let table = entity.table.clone();
        let holder = statements::holder();
        // The record being registered on is `register_webhook`'s first
        // parameter.
        let new_holder = jadpo_sql::placeholder(0);
        // Without policy, still only this entity's records' addresses:
        // another entity's records may keep theirs in the same table.
        let own = statements::own(&table);
        Some(WebhooksPlan {
            entity: entity.name.clone(),
            store,
            lock: self.gated(entity, Effect::Update, 1, &new_holder, |held| {
                statements::lock(&table, held)
            }),
            lock_plain: statements::lock(&table, "TRUE"),
            list: self.gated(entity, Effect::Read, 1, &holder, statements::list),
            list_plain: statements::list(&own),
            remove: self.gated(entity, Effect::Update, 1, &holder, statements::remove),
            remove_plain: statements::remove(&own),
            addresses: statements::addresses(&table),
        })
    }
}
