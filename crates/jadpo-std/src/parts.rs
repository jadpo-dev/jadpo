//! The parts of the runtime a Worker can leave out (docs/compiler-runtime.md
//! §2.5, "A Worker's size"): each a feature of the language an app may use
//! none of, whose code is a good part of the module Cloudflare limits the
//! size of, and checks whole at each start.
//!
//! Each part is a constant every runtime crate asks before it starts that
//! part's work. It is `true` in every build but a Worker's, whose crate
//! turns on the Cargo feature `without-<part>` for each part its plan has
//! no use for (`jadpo-codegen`, `parts`), so what the constant guards is
//! never compiled into the module. Leaving a part out is what has to be
//! asked for, so a build that says nothing carries everything, and one
//! that asks wrongly answers as though the app had none of the feature:
//! the guarded work is what the plan says it never does.

use crate::connections::ConnectionDriver;
use crate::http::Run;
use crate::runtime_plan::RuntimePlan;
use crate::subscriber::Target;

macro_rules! parts {
    ($($(#[$doc:meta])* $constant:ident $variant:ident $feature:literal,)*) => {
        $($(#[$doc])* pub const $constant: bool = !cfg!(feature = $feature);)*

        /// A part of the runtime a Worker can leave out.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Part {
            $($(#[$doc])* $variant,)*
        }

        impl Part {
            pub const ALL: &'static [Part] = &[$(Part::$variant,)*];

            /// The Cargo feature of this crate that leaves it out.
            pub fn without(self) -> &'static str {
                match self {
                    $(Part::$variant => $feature,)*
                }
            }

            /// Whether this build carries it.
            pub fn carried(self) -> bool {
                match self {
                    $(Part::$variant => $constant,)*
                }
            }
        }
    };
}

parts! {
    /// Pages, their forms, components and sign-in page (area 22).
    PAGES Pages "without-pages",
    /// Passkeys, and requests confirmed with one (area 8).
    PASSKEYS Passkeys "without-passkeys",
    /// Magic links and codes (area 8).
    MAGIC_LINKS MagicLinks "without-magic-links",
    /// Signing in with a provider (area 8, "Providers").
    SIGN_IN_PROVIDERS SignInProviders "without-sign-in-providers",
    /// Connections whose credential is an OAuth grant (area 11).
    GRANTS Grants "without-grants",
    /// Data requests (area 15, "Data requests").
    PRIVACY Privacy "without-privacy",
    /// Acting as an OAuth provider (area 8).
    OAUTH_PROVIDER OAuthProvider "without-oauth-provider",
    /// Actions as tools for agents (area 7).
    MCP Mcp "without-mcp",
    /// Emails (area 16).
    EMAILS Emails "without-emails",
    /// Batches (area 12).
    BATCHES Batches "without-batches",
    /// Webhooks, queues and polls the app receives (area 11).
    RECEIVING Receiving "without-receiving",
    /// Stores of files (area 16).
    FILES Files "without-files",
    /// Erasing a person (area 15).
    ERASURE Erasure "without-erasure",
    /// Records searched in an engine (area 16).
    SEARCH Search "without-search",
    /// Caches of queries and records (area 6).
    CACHES Caches "without-caches",
    /// Entities in Redis (area 6).
    REDIS Redis "without-redis",
    /// Telemetry sent to a collector (area 16).
    TELEMETRY Telemetry "without-telemetry",
    /// Analytics (area 16).
    ANALYTICS Analytics "without-analytics",
    /// `geo`'s operations (area 20).
    GEO Geo "without-geo",
    /// `Html`, `Markdown` and rich text (area 19, "Text formats").
    MARKUP Markup "without-markup",
}

impl Part {
    /// Whether `plan` names a use of it. What only a program's bodies or
    /// its types' names say, [`Part::Geo`] and [`Part::Markup`], the
    /// compiler finds there itself, so neither is ever named here.
    pub fn named_by(self, plan: &RuntimePlan) -> bool {
        let routes = &plan.routes;
        let identity = routes.identity.as_ref();
        let runs = |of: fn(&Run) -> bool| routes.routes.iter().any(|route| of(&route.run));
        let connects = |to: fn(&ConnectionDriver) -> bool| {
            plan.connections
                .iter()
                .any(|connection| to(&connection.driver))
        };
        let delivers = |to: fn(&Target) -> bool| {
            plan.events
                .subscribers
                .iter()
                .any(|subscriber| to(&subscriber.target))
        };
        match self {
            Part::Pages => {
                !routes.pages.is_empty()
                    || !routes.forms.is_empty()
                    || !routes.apps.is_empty()
                    || !routes.components.is_empty()
                    || !routes.keeps.is_empty()
                    || !routes.pictures.is_empty()
                    || !routes.files.is_empty()
                    || routes.sign_in.is_some()
                    || routes.script.is_some()
                    || routes.site.is_some()
                    || plan.schedules.page_answers.is_some()
            }
            Part::Passkeys => {
                identity.is_some_and(|identity| identity.passkeys.is_some())
                    || routes.routes.iter().any(|route| route.confirm)
                    || runs(|run| matches!(run, Run::Passkey(_) | Run::Confirmation(_)))
            }
            Part::MagicLinks => {
                identity.is_some_and(|identity| identity.magic_links.is_some())
                    || runs(|run| matches!(run, Run::MagicLink(_)))
            }
            Part::SignInProviders => {
                identity.is_some_and(|identity| identity.providers.is_some())
                    || runs(|run| matches!(run, Run::Provider(..)))
            }
            Part::Grants => {
                identity.is_some_and(|identity| identity.grants.is_some())
                    || runs(|run| matches!(run, Run::Grant(..)))
            }
            Part::Privacy => {
                identity.is_some_and(|identity| identity.privacy.is_some())
                    || plan.events.privacy.is_some()
                    || delivers(|target| matches!(target, Target::PrivacySteps { .. }))
                    || runs(|run| matches!(run, Run::Privacy(_)))
            }
            Part::OAuthProvider => {
                identity.is_some_and(|identity| identity.oauth.is_some())
                    || runs(|run| matches!(run, Run::OAuth(_)))
            }
            Part::Mcp => !routes.mcp.is_empty(),
            Part::Emails => {
                !plan.events.emails.emails.is_empty()
                    || plan.events.emails.connection.is_some()
                    || delivers(|target| matches!(target, Target::Email { .. }))
                    || plan.events.emails.bulk.is_some()
                    || runs(|run| matches!(run, Run::Unsubscribe { .. }))
            }
            Part::Batches => !plan.batches.is_empty() || !plan.schedules.cleanup_batches.is_empty(),
            Part::Receiving => {
                !plan.providers.webhooks.is_empty()
                    || !plan.providers.queues.is_empty()
                    || !plan.providers.polls.is_empty()
                    || plan.schedules.received.is_some()
                    || plan.schedules.parked.is_some()
            }
            Part::Files => {
                !plan.events.files.counters.is_empty()
                    || !plan.sites.uploads.is_empty()
                    || delivers(|target| matches!(target, Target::Files { .. }))
                    || connects(|driver| {
                        matches!(
                            driver,
                            ConnectionDriver::S3(_) | ConnectionDriver::Disk { .. }
                        )
                    })
            }
            Part::Erasure => {
                plan.events.erasure != crate::erasure::ErasurePlan::default()
                    || delivers(|target| {
                        matches!(
                            target,
                            Target::ErasureIn { .. }
                                | Target::ErasureLog(_)
                                | Target::ErasureAt { .. }
                        )
                    })
            }
            Part::Search => {
                !plan.events.search.engines.is_empty()
                    || delivers(|target| matches!(target, Target::Search { .. }))
            }
            Part::Caches => {
                routes.routes.iter().any(|route| route.cache.is_some())
                    || plan
                        .sites
                        .writes
                        .iter()
                        .any(|write| !write.clears.is_empty())
                    || plan.purges.iter().any(|purge| !purge.clears.is_empty())
                    || !plan.events.erasure.clears.is_empty()
            }
            Part::Redis => connects(|driver| matches!(driver, ConnectionDriver::Redis { .. })),
            Part::Telemetry => plan.telemetry.is_some(),
            Part::Analytics => {
                routes.analytics.is_some()
                    || plan.schedules.analytics.is_some()
                    // Its versions are given by visits.
                    || plan.flags.flags.iter().any(|flag| flag.experiment.is_some())
            }
            Part::Geo | Part::Markup => false,
        }
    }

    /// The parts `plan` names that this build was made without: none, but
    /// for a mistake of Jadpo's own, which a Worker refuses to start on
    /// rather than serve without them.
    pub fn missing(plan: &RuntimePlan) -> Vec<Part> {
        Part::ALL
            .iter()
            .copied()
            .filter(|part| !part.carried() && part.named_by(plan))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build without a part its plan names says which, so a Worker built
    /// wrongly doesn't start. Built with every part here; `--features
    /// without-pages,without-markup` shows the other side.
    #[test]
    fn a_part_left_out_is_missed_only_by_a_plan_that_names_it() {
        let mut plan = RuntimePlan::default();
        assert_eq!(Part::missing(&plan), []);
        plan.schedules.page_answers = Some("main".into());
        let missing: &[Part] = if PAGES { &[] } else { &[Part::Pages] };
        assert_eq!(Part::missing(&plan), missing);
    }

    /// Without the sanitiser, HTML is text and no more.
    #[test]
    fn html_is_escaped_whole_without_its_sanitiser() {
        let shown = crate::standard::markup::sanitise("<b>a</b><script>b</script>");
        if MARKUP {
            assert_eq!(shown, "<b>a</b>");
        } else {
            assert!(!shown.contains('<'), "{shown}");
        }
    }
}
