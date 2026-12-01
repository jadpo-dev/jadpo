//! `jadpo email check-domain [<domain>]` (area 16, "`jadpo email
//! check-domain`"; chunks 7.3c2 and L2f): the sending domain's records,
//! each with the one change that fixes it.
//!
//! Without a provider of its own it reads SPF at the domain, DKIM at each
//! `--selector` and DMARC. When `email: { connection: }` names a mail
//! package whose `provide email` declares `domain: { }`, the provider's
//! own records are read instead: SPF where it says, with its include; a
//! key, or a `CNAME` to its keys, at each of its selectors; its return
//! path; and whether DMARC's alignment lets its mail pass. A selector or
//! a name with `*`, which differs by account, is matched by pattern, and a
//! selector of that kind is checked once `--selector` gives it.
//!
//! The lookups go through [`Resolver`], which its tests fake: DNS is the
//! only thing it reaches, and the domain goes nowhere else.

use std::path::Path;

use jadpo_check::mail::{DomainRecords, PointsTo};
use jadpo_diag::Diagnostic;
use jadpo_term::{Block, Cell, Fact, Json, Outcome, Screen, Symbol, Table};

use crate::email::{count, problem};
use crate::run::{Call, Reply};

/// Where `jadpo email check-domain` reads records.
pub(crate) trait Resolver {
    /// Every `TXT` record at `name`, each one's strings joined: none when
    /// the name has none; why it couldn't be asked otherwise.
    fn txt(&self, name: &str) -> Result<Vec<String>, String>;
    /// The name `name` is an alias of: none when it is no alias.
    fn cname(&self, name: &str) -> Result<Option<String>, String>;
    /// The hosts `name`'s `MX` records name, the most preferred first.
    fn mx(&self, name: &str) -> Result<Vec<String>, String>;
}

/// The system's name server.
struct SystemResolver(Option<std::net::SocketAddr>);

impl SystemResolver {
    fn server(&self) -> Result<std::net::SocketAddr, String> {
        self.0
            .ok_or_else(|| jadpo_host_native::dns::DnsError::NoServer.to_string())
    }
}

impl Resolver for SystemResolver {
    fn txt(&self, name: &str) -> Result<Vec<String>, String> {
        jadpo_host_native::dns::txt(self.server()?, name).map_err(|error| error.to_string())
    }

    fn cname(&self, name: &str) -> Result<Option<String>, String> {
        jadpo_host_native::dns::cname(self.server()?, name).map_err(|error| error.to_string())
    }

    fn mx(&self, name: &str) -> Result<Vec<String>, String> {
        jadpo_host_native::dns::mx(self.server()?, name).map_err(|error| error.to_string())
    }
}

/// A mail provider whose package declares the records it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Provider {
    /// As people know it: `Resend`, from `Resend.v1`.
    pub name: String,
    /// The connection `email:` names.
    pub connection: String,
    pub records: DomainRecords,
}

/// What the app says about whose records to check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sender {
    /// A provider's own records.
    Provider(Provider),
    /// The generic records: SMTP, or no `email:` connection.
    Generic,
    /// A mail package that declares no records, by its provider's name.
    Undeclared(String),
    /// The app couldn't be read, so its provider is unknown.
    Unread,
}

pub(crate) fn run(call: &Call, root: &Path) -> Reply {
    let arguments = &call.arguments;
    if arguments.len() > 2 {
        return Reply::failed(problem(
            "`jadpo email check-domain` takes at most one domain".to_string(),
            format!("It was given `{}`.", arguments[1..].join(" ")),
            "Run `jadpo email check-domain <domain>`".to_string(),
        ));
    }
    let given = arguments
        .get(1)
        .map(|domain| domain.trim_end_matches('.').to_ascii_lowercase());
    let (from, sender) = read_app(root, &call.environment);
    let domain = match (given, from) {
        (Some(domain), _) => domain,
        (None, Ok(domain)) => domain,
        (None, Err(problem)) => return Reply::failed(*problem),
    };
    let resolver = SystemResolver(jadpo_host_native::dns::system_server());
    check_domain(&domain, &call.all("--selector"), &sender, &resolver)
}

/// The app's sending domain, from `application { email: { from: } }`
/// (the address written out, or the setting's value from the
/// environment, `.env.local` or its default), and whose records it needs.
fn read_app(
    root: &Path,
    environment: &jadpo_term::Environment,
) -> (Result<String, Box<Diagnostic>>, Sender) {
    let give = |reason: String| {
        Box::new(problem(
            "The sending domain can't be read".to_string(),
            reason,
            "Give the domain: `jadpo email check-domain <domain>`".to_string(),
        ))
    };
    let loaded = jadpo_db::load(root);
    let Ok(prepared) = jadpo_interp::Prepared::load(&loaded.db, loaded.project) else {
        return (
            Err(give(
                "It is read from `email: { from: }` in `app.jadpo`, and the project has errors, so it can't be read.".to_string(),
            )),
            Sender::Unread,
        );
    };
    let emails = &prepared.plan().events().emails;
    let sender = match &emails.connection {
        None => Sender::Generic,
        Some(connection) => {
            let package = jadpo_check::connections::package_connections(&loaded.db, loaded.project)
                .connections
                .iter()
                .find(|known| &known.name == connection)
                .map(|known| known.package.clone());
            match package {
                None => Sender::Generic,
                Some(package) => {
                    let name = package
                        .split_once('.')
                        .map_or(package.as_str(), |(name, _)| name)
                        .to_string();
                    match jadpo_check::mail::mapping_of(&loaded.db, loaded.project, connection)
                        .and_then(|mapping| mapping.domain.clone())
                    {
                        Some(records) => Sender::Provider(Provider {
                            name,
                            connection: connection.clone(),
                            records,
                        }),
                        None => Sender::Undeclared(name),
                    }
                }
            }
        }
    };
    let address = match &emails.from {
        None => {
            return (
                Err(give(
                    "It is read from `email: { from: }` in `app.jadpo`, and the app names no address to send from.".to_string(),
                )),
                sender,
            );
        }
        Some(jadpo_std::email::Sender::Address(address)) => address.clone(),
        Some(jadpo_std::email::Sender::Setting(at)) => {
            let plan = prepared.plan().config();
            let Some(field) = plan.fields.get(*at as usize) else {
                return (
                    Err(give(
                        "`email: { from: }` names a setting this build doesn't have.".to_string(),
                    )),
                    sender,
                );
            };
            use jadpo_runtime::config::Variables as _;
            let layered = match crate::config::Layered::new(root, environment) {
                Ok(layered) => layered,
                Err(problem) => return (Err(problem), sender),
            };
            match layered
                .variable(&field.variable)
                .or_else(|| field.default.clone())
            {
                Some(value) => value,
                None => {
                    return (
                        Err(give(format!(
                            "`email: {{ from: }}` reads `config.{}`, and nothing gives it a value: `{}` isn't set and it has no default.",
                            field.name, field.variable
                        ))),
                        sender,
                    );
                }
            }
        }
    };
    let domain = match address.rsplit_once('@') {
        Some((_, domain)) if !domain.is_empty() => Ok(domain
            .trim_end_matches(['>', ' '])
            .trim_end_matches('.')
            .to_ascii_lowercase()),
        _ => Err(give(format!("`{address}` isn't an email address."))),
    };
    (domain, sender)
}

/// How one record fared.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    Passes,
    /// Works, but should change.
    Alert,
    Fails,
    /// Not looked up: what it needs first.
    Unchecked,
}

/// What one record check found.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DomainRecord {
    /// `SPF`, `DKIM`, `return path`, `DMARC`, `alignment`.
    kind: &'static str,
    /// The name its record is at.
    at: String,
    verdict: Verdict,
    /// The record as found, when one was.
    record: Option<String>,
    /// What is wrong, as a headline, when something is.
    problem: Option<String>,
    /// The one change that fixes it.
    next: Option<String>,
}

impl DomainRecord {
    fn new(kind: &'static str, at: &str, verdict: Verdict) -> DomainRecord {
        DomainRecord {
            kind,
            at: at.to_string(),
            verdict,
            record: None,
            problem: None,
            next: None,
        }
    }

    fn found(mut self, record: impl Into<String>) -> DomainRecord {
        self.record = Some(record.into());
        self
    }

    fn fix(mut self, problem: impl Into<String>, next: impl Into<String>) -> DomainRecord {
        self.problem = Some(problem.into());
        self.next = Some(next.into());
        self
    }
}

/// Whether `name` matches `pattern`, ignoring case and a final dot, each
/// `*` standing for one or more characters.
pub(crate) fn matches(pattern: &str, name: &str) -> bool {
    fn from(pattern: &[u8], name: &[u8]) -> bool {
        match pattern.split_first() {
            None => name.is_empty(),
            Some((b'*', rest)) => (1..=name.len()).any(|taken| from(rest, &name[taken..])),
            Some((first, rest)) => name
                .split_first()
                .is_some_and(|(head, tail)| head == first && from(rest, tail)),
        }
    }
    let pattern = pattern.trim_end_matches('.').to_ascii_lowercase();
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    from(pattern.as_bytes(), name.as_bytes())
}

/// `pattern` as a fix writes it: whole, and with what to put for `*`.
fn pointing_to(pattern: &str, provider: &str) -> String {
    if pattern.contains('*') {
        format!("`{pattern}`, with `*` as {provider}'s set-up page gives it")
    } else {
        format!("`{pattern}`")
    }
}

/// `at` under `domain`, or the domain itself.
fn under(at: Option<&str>, domain: &str) -> String {
    match at {
        Some(at) => format!("{at}.{domain}"),
        None => domain.to_string(),
    }
}

/// Every record the domain needs to send mail that is trusted, read
/// through `resolver`: the provider's own when `sender` has one.
fn domain_checks(
    domain: &str,
    selectors: &[&str],
    sender: &Sender,
    resolver: &dyn Resolver,
) -> Vec<DomainRecord> {
    let provider = match sender {
        Sender::Provider(provider) => Some(provider),
        _ => None,
    };
    let records = provider.map(|provider| &provider.records);
    let mut out = Vec::new();
    match (provider, records.and_then(|records| records.spf.as_ref())) {
        (Some(provider), Some(spf)) => out.push(self::spf(
            &under(spf.at.as_deref(), domain),
            Some((&provider.name, &spf.include)),
            resolver,
        )),
        _ => out.push(self::spf(domain, None, resolver)),
    }
    // The selectors `--selector` gives that no provider selector takes.
    let mut extra: Vec<&str> = selectors.to_vec();
    if let (Some(provider), Some(dkim)) = (provider, records.and_then(|r| r.dkim.as_ref())) {
        for declared in &dkim.selectors {
            if !declared.contains('*') {
                extra.retain(|given| !given.eq_ignore_ascii_case(declared));
                out.push(provider_dkim(
                    domain,
                    declared,
                    dkim.cname.as_deref(),
                    provider,
                    resolver,
                ));
                continue;
            }
            let given: Vec<&str> = extra
                .iter()
                .copied()
                .filter(|given| matches(declared, given))
                .collect();
            extra.retain(|selector| !given.contains(selector));
            if given.is_empty() {
                out.push(
                    DomainRecord::new(
                        "DKIM",
                        &format!("{declared}._domainkey.{domain}"),
                        Verdict::Unchecked,
                    )
                    .fix(
                        format!(
                            "{} signs with a selector of its own for each domain, `{declared}`",
                            provider.name
                        ),
                        format!(
                            "Run again with `--selector <name>`, the selector on {}'s DKIM set-up page",
                            provider.name
                        ),
                    ),
                );
            }
            for selector in given {
                out.push(provider_dkim(
                    domain,
                    selector,
                    dkim.cname.as_deref(),
                    provider,
                    resolver,
                ));
            }
        }
    } else if extra.is_empty() {
        out.push(
            DomainRecord::new(
                "DKIM",
                &format!("<selector>._domainkey.{domain}"),
                Verdict::Unchecked,
            )
            .fix(
                "DKIM needs the selector your provider signs with",
                "Run again with `--selector <name>`; your provider's DKIM set-up page names it",
            ),
        );
    }
    for selector in extra {
        out.push(dkim(domain, selector, None, resolver));
    }
    if let (Some(provider), Some(path)) = (provider, records.and_then(|r| r.return_path.as_ref())) {
        out.push(return_path(
            &under(Some(&path.at), domain),
            &path.points_to,
            provider,
            resolver,
        ));
    }
    let dmarc = self::dmarc(domain, resolver);
    // Alignment means something once one record sets a policy.
    let policy = matches!(dmarc.verdict, Verdict::Passes | Verdict::Alert)
        .then(|| dmarc.record.clone())
        .flatten();
    out.push(dmarc);
    if let Some(provider) = provider {
        out.push(alignment(domain, provider, policy.as_deref()));
    }
    out
}

fn lookup_failed(kind: &'static str, at: &str, why: String) -> DomainRecord {
    DomainRecord::new(kind, at, Verdict::Unchecked).fix(
        format!("{kind}'s record at `{at}` couldn't be looked up: {why}"),
        "Check this machine's connection, then run it again",
    )
}

/// The SPF record at `at`, which must include `include`, the provider's,
/// when one is given.
fn spf(at: &str, include: Option<(&str, &str)>, resolver: &dyn Resolver) -> DomainRecord {
    let records = match resolver.txt(at) {
        Ok(records) => records,
        Err(why) => return lookup_failed("SPF", at, why),
    };
    let found: Vec<&String> = records
        .iter()
        .filter(|record| {
            let lower = record.trim().to_ascii_lowercase();
            lower == "v=spf1" || lower.starts_with("v=spf1 ")
        })
        .collect();
    let check = |verdict| DomainRecord::new("SPF", at, verdict);
    let [record] = found.as_slice() else {
        if found.is_empty() {
            let next = match include {
                Some((_, include)) => {
                    format!("Add a TXT record at `{at}`: `v=spf1 include:{include} ~all`")
                }
                None => format!(
                    "Add a TXT record at `{at}`: `v=spf1 include:<your provider's SPF domain> -all`, as your provider's set-up page gives it"
                ),
            };
            return check(Verdict::Fails).fix(format!("No SPF record at `{at}`"), next);
        }
        return check(Verdict::Fails).found(found[0].clone()).fix(
            format!(
                "{} SPF records at `{at}`; receivers read that as none",
                found.len()
            ),
            "Merge them into one `v=spf1` record",
        );
    };
    let record = record.to_string();
    let terms: Vec<String> = record
        .split_whitespace()
        .skip(1)
        .map(str::to_ascii_lowercase)
        .collect();
    let all = terms
        .iter()
        .find(|term| term.trim_start_matches(['+', '-', '~', '?']) == "all");
    let lookups = terms
        .iter()
        .filter(|term| {
            let term = term.trim_start_matches(['+', '-', '~', '?']);
            term == "a"
                || term == "mx"
                || term == "ptr"
                || [
                    "a:",
                    "a/",
                    "mx:",
                    "mx/",
                    "include:",
                    "exists:",
                    "ptr:",
                    "redirect=",
                ]
                .iter()
                .any(|prefix| term.starts_with(prefix))
        })
        .count();
    let included = include.is_none_or(|(_, include)| {
        terms.iter().any(|term| {
            term.trim_start_matches('+')
                .strip_prefix("include:")
                .is_some_and(|domain| domain.trim_end_matches('.') == include)
        })
    });
    match all.map(String::as_str) {
        Some("+all" | "all") => check(Verdict::Fails).found(record).fix(
            "SPF lets any server send as this domain (`+all`)",
            "End the record with `-all` or `~all`",
        ),
        _ if !included => {
            let (provider, include) = include.unwrap_or_default();
            let next = match all {
                Some(all) => {
                    format!("Add `include:{include}` to the record at `{at}`, before its `{all}`")
                }
                None => format!("Add `include:{include}` to the record at `{at}`"),
            };
            check(Verdict::Fails).found(record).fix(
                format!("SPF at `{at}` doesn't include {provider}'s servers"),
                next,
            )
        }
        _ if lookups > 10 => check(Verdict::Fails).found(record).fix(
            format!("SPF needs at least {lookups} DNS lookups; receivers stop at 10"),
            "Remove the includes your mail doesn't go through, or flatten them into addresses",
        ),
        Some("-all" | "~all") => check(Verdict::Passes).found(record),
        _ => check(Verdict::Alert).found(record).fix(
            "SPF doesn't say what to do with other servers",
            "End the record with `-all` or `~all`",
        ),
    }
}

/// A provider's selector: a `CNAME` to its keys when it keeps them, or a
/// key at the domain.
fn provider_dkim(
    domain: &str,
    selector: &str,
    cname: Option<&str>,
    provider: &Provider,
    resolver: &dyn Resolver,
) -> DomainRecord {
    match cname {
        Some(pattern) => {
            let at = format!("{selector}._domainkey.{domain}");
            points(
                "DKIM",
                &at,
                &PointsTo::Cname(pattern.to_string()),
                provider,
                resolver,
            )
        }
        None => dkim(domain, selector, Some(&provider.name), resolver),
    }
}

/// The key at `<selector>._domainkey.<domain>`.
fn dkim(
    domain: &str,
    selector: &str,
    provider: Option<&str>,
    resolver: &dyn Resolver,
) -> DomainRecord {
    let at = format!("{selector}._domainkey.{domain}");
    let records = match resolver.txt(&at) {
        Ok(records) => records,
        Err(why) => return lookup_failed("DKIM", &at, why),
    };
    let found = records.iter().find(|record| {
        let lower = record.to_ascii_lowercase();
        lower.contains("p=") && (lower.starts_with("v=dkim1") || lower.contains("k="))
            || lower.trim_start().starts_with("p=")
    });
    let Some(record) = found else {
        let next = match provider {
            Some(provider) => format!(
                "Add a TXT record at `{at}` holding the key on {provider}'s domain page: `p=<key>`"
            ),
            None => format!(
                "Add the record your provider gives for selector `{selector}`, or check the selector"
            ),
        };
        return DomainRecord::new("DKIM", &at, Verdict::Fails)
            .fix(format!("No DKIM key at `{at}`"), next);
    };
    let key = record
        .split(';')
        .map(str::trim)
        .find_map(|tag| tag.strip_prefix("p=").or_else(|| tag.strip_prefix("P=")))
        .unwrap_or_default();
    if key.trim().is_empty() {
        return DomainRecord::new("DKIM", &at, Verdict::Fails)
            .found(record.clone())
            .fix(
                format!("The DKIM key at `{at}` is revoked (`p=` is empty)"),
                "Publish the key your provider signs with now",
            );
    }
    DomainRecord::new("DKIM", &at, Verdict::Passes).found(record.clone())
}

/// The provider's return path at `at`.
fn return_path(
    at: &str,
    points_to: &PointsTo,
    provider: &Provider,
    resolver: &dyn Resolver,
) -> DomainRecord {
    points("return path", at, points_to, provider, resolver)
}

/// A record at `at` that must point where the provider says: an `MX` or a
/// `CNAME` whose name matches its pattern.
fn points(
    kind: &'static str,
    at: &str,
    points_to: &PointsTo,
    provider: &Provider,
    resolver: &dyn Resolver,
) -> DomainRecord {
    let (record, pattern, found) = match points_to {
        PointsTo::Mx(pattern) => ("MX", pattern, resolver.mx(at)),
        PointsTo::Cname(pattern) => (
            "CNAME",
            pattern,
            resolver.cname(at).map(|name| name.into_iter().collect()),
        ),
    };
    let found = match found {
        Ok(found) => found,
        Err(why) => return lookup_failed(kind, at, why),
    };
    let add = format!(
        "{} {record} record at `{at}` pointing to {}",
        if record == "MX" { "an" } else { "a" },
        pointing_to(pattern, &provider.name)
    );
    if found.is_empty() {
        return DomainRecord::new(kind, at, Verdict::Fails).fix(
            format!("No {record} record at `{at}`"),
            format!("Add {add}"),
        );
    }
    let shown = format!("{record} {}", found.join(", "));
    if found.iter().any(|name| matches(pattern, name)) {
        return DomainRecord::new(kind, at, Verdict::Passes).found(shown);
    }
    DomainRecord::new(kind, at, Verdict::Fails)
        .found(shown)
        .fix(
            format!("`{at}` points to `{}`, not to {}", found[0], provider.name),
            format!("Change it to {add}"),
        )
}

fn dmarc(domain: &str, resolver: &dyn Resolver) -> DomainRecord {
    let at = format!("_dmarc.{domain}");
    let records = match resolver.txt(&at) {
        Ok(records) => records,
        Err(why) => return lookup_failed("DMARC", &at, why),
    };
    let found: Vec<&String> = records
        .iter()
        .filter(|record| record.trim().to_ascii_lowercase().starts_with("v=dmarc1"))
        .collect();
    let check = |verdict| DomainRecord::new("DMARC", &at, verdict);
    let [record] = found.as_slice() else {
        if found.is_empty() {
            return check(Verdict::Fails).fix(
                format!("No DMARC record at `{at}`"),
                format!(
                    "Add a TXT record at `{at}`: `v=DMARC1; p=quarantine; rua=mailto:dmarc@{domain}`"
                ),
            );
        }
        return check(Verdict::Fails).found(found[0].clone()).fix(
            format!(
                "{} DMARC records at `{at}`; receivers read that as none",
                found.len()
            ),
            "Keep one `v=DMARC1` record",
        );
    };
    let record = record.to_string();
    match tag(&record, "p").as_deref() {
        Some("quarantine" | "reject") => check(Verdict::Passes).found(record),
        Some("none") => check(Verdict::Alert).found(record).fix(
            "DMARC only monitors (`p=none`): mail that fails still gets through",
            "Once its reports show your mail passing, move to `p=quarantine`, then `p=reject`",
        ),
        _ => check(Verdict::Fails).found(record).fix(
            "DMARC names no policy (`p=`)",
            "Add `p=quarantine` or `p=reject`",
        ),
    }
}

/// A DMARC record's tag `name`, its value in lower case.
fn tag(record: &str, name: &str) -> Option<String> {
    record.split(';').map(str::trim).find_map(|tag| {
        let (key, value) = tag.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().to_ascii_lowercase())
    })
}

/// Whether the provider's mail passes DMARC's alignment, read from
/// `policy`, the domain's one DMARC record: SPF aligns when the provider's
/// return path is the domain, or under it unless `aspf=s`; DKIM aligns
/// when the provider signs with keys at the domain. Mail passes DMARC
/// when either aligns.
fn alignment(domain: &str, provider: &Provider, policy: Option<&str>) -> DomainRecord {
    let at = format!("_dmarc.{domain}");
    let Some(policy) = policy else {
        return DomainRecord::new("alignment", &at, Verdict::Unchecked);
    };
    let records = &provider.records;
    let bounces = match (&records.return_path, &records.spf) {
        (Some(path), _) => Some(under(Some(&path.at), domain)),
        (None, Some(spf)) => Some(under(spf.at.as_deref(), domain)),
        (None, None) => None,
    };
    let strict = tag(policy, "aspf").as_deref() == Some("s");
    let spf_relaxed = bounces
        .as_deref()
        .is_some_and(|name| name == domain || name.ends_with(&format!(".{domain}")));
    let spf_aligns = bounces
        .as_deref()
        .is_some_and(|name| name == domain || (!strict && spf_relaxed));
    let dkim_aligns = records.dkim.is_some();
    let check = |verdict| DomainRecord::new("alignment", &at, verdict).found(policy.to_string());
    let name = &provider.name;
    match (spf_aligns, dkim_aligns) {
        (true, true) => check(Verdict::Passes),
        (false, _) if strict && spf_relaxed => {
            let bounces = bounces.unwrap_or_default();
            if dkim_aligns {
                check(Verdict::Alert).fix(
                    format!(
                        "`aspf=s` keeps SPF from aligning: {name}'s return path is `{bounces}`, under `{domain}`"
                    ),
                    format!(
                        "Remove `aspf=s` from the record at `{at}`; until then only DKIM passes DMARC for {name}'s mail"
                    ),
                )
            } else {
                check(Verdict::Fails).fix(
                    format!("Neither SPF nor DKIM aligns, so DMARC fails all of {name}'s mail"),
                    format!(
                        "Remove `aspf=s` from the record at `{at}`, so `{bounces}` aligns with `{domain}`"
                    ),
                )
            }
        }
        (true, false) | (false, true) => check(Verdict::Passes),
        (false, false) => check(Verdict::Fails).fix(
            format!("Neither SPF nor DKIM aligns, so DMARC fails all of {name}'s mail"),
            format!("Set up {name}'s DKIM records for `{domain}`, as its domain page gives them"),
        ),
    }
}

/// `jadpo email check-domain`'s screen for `domain`.
fn check_domain(
    domain: &str,
    selectors: &[&str],
    sender: &Sender,
    resolver: &dyn Resolver,
) -> Reply {
    let checks = domain_checks(domain, selectors, sender, resolver);
    let mut screen = Screen::new();
    let mut table = Table::new(["record", "state", "at"]);
    for check in &checks {
        table = table.row(vec![
            Cell::text(check.kind),
            match check.verdict {
                Verdict::Passes => Cell::state(Symbol::Success, "passes"),
                Verdict::Alert => Cell::state(Symbol::Warning, "alert"),
                Verdict::Fails => Cell::state(Symbol::Failure, "fails"),
                Verdict::Unchecked => Cell::state(Symbol::Skipped, "not checked"),
            },
            Cell::muted(check.at.clone()),
        ]);
    }
    screen.push(Block::Table(table));
    for check in &checks {
        let (Some(problem), Some(next)) = (&check.problem, &check.next) else {
            continue;
        };
        let mut fields = Vec::new();
        if let Some(record) = &check.record {
            fields.push(("record".to_string(), record.clone()));
        }
        fields.push(("next".to_string(), next.clone()));
        match check.verdict {
            Verdict::Fails => screen.push(Block::Failed {
                subject: problem.clone(),
                fields,
            }),
            _ => {
                screen.push(Block::Alerts(vec![problem.clone()]));
                screen.push(Block::Fields(fields));
            }
        }
    }
    let about = match sender {
        Sender::Provider(provider) => Some(format!(
            "{}'s own records, as the `{}` connection's package declares them.",
            provider.name, provider.connection
        )),
        Sender::Generic => None,
        Sender::Undeclared(name) => Some(format!(
            "{name}'s package declares no records of its own, so these are the records any sender needs."
        )),
        Sender::Unread => Some(
            "The project has errors, so the records its mail provider needs weren't checked; run `jadpo check`.".to_string(),
        ),
    };
    let mut notes = Vec::new();
    if let Some(about) = about {
        notes.push(("provider", about));
    }
    notes.push((
        "note",
        "Records in place are needed for mail to be trusted, never enough: they can't predict whether Gmail, Outlook or any other provider puts a mail in the inbox, since each uses its own filters and the sender's history.".to_string(),
    ));
    screen.push(Block::fields(notes));
    let tally = |verdict: Verdict| {
        checks
            .iter()
            .filter(|check| check.verdict == verdict)
            .count()
    };
    let (failed, alerts, passed, unchecked) = (
        tally(Verdict::Fails),
        tally(Verdict::Alert),
        tally(Verdict::Passes),
        tally(Verdict::Unchecked),
    );
    let mut facts = Vec::new();
    if failed > 0 {
        facts.push(Fact::problem(format!("{failed} failed")));
    }
    if alerts > 0 {
        facts.push(Fact {
            text: count(alerts, "alert"),
            tone: Some(jadpo_term::Token::Warning),
        });
    }
    facts.push(Fact::plain(format!("{passed} passed")));
    if unchecked > 0 {
        facts.push(Fact::plain(format!("{unchecked} not checked")));
    }
    if let Sender::Provider(provider) = sender {
        facts.push(Fact::plain(format!("{}'s records", provider.name)));
    }
    let outcome = if failed > 0 {
        Outcome::Failure
    } else {
        Outcome::Success
    };
    screen.push(
        Block::summary(outcome, domain.to_string(), facts).with_plain_headline("check-domain"),
    );
    let provider = match sender {
        Sender::Provider(provider) => Json::from(provider.name.as_str()),
        Sender::Undeclared(name) => Json::from(name.as_str()),
        Sender::Generic | Sender::Unread => Json::Null,
    };
    let data = Json::object([
        ("domain", Json::from(domain)),
        ("passed", Json::from(failed == 0)),
        ("provider", provider),
        (
            "providerRecords",
            Json::from(match sender {
                Sender::Provider(_) => "checked",
                Sender::Generic => "none",
                Sender::Undeclared(_) => "undeclared",
                Sender::Unread => "unread",
            }),
        ),
        (
            "records",
            Json::array(checks.iter().map(|check| {
                let text = |value: &Option<String>| value.as_deref().map_or(Json::Null, Json::from);
                Json::object([
                    ("kind", Json::from(check.kind)),
                    ("at", Json::from(check.at.as_str())),
                    (
                        "state",
                        Json::from(match check.verdict {
                            Verdict::Passes => "passes",
                            Verdict::Alert => "alert",
                            Verdict::Fails => "fails",
                            Verdict::Unchecked => "not_checked",
                        }),
                    ),
                    ("record", text(&check.record)),
                    ("problem", text(&check.problem)),
                    ("next", text(&check.next)),
                ])
            })),
        ),
    ]);
    Reply::screen(screen, data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_check::mail::{DkimRecords, ReturnPath, SpfRecord};
    use std::collections::BTreeMap;

    /// Answers from a table, never a name server: a `TXT` question by its
    /// name, a `CNAME` or `MX` one by `CNAME <name>` or `MX <name>`.
    struct Fake(BTreeMap<&'static str, Result<Vec<&'static str>, &'static str>>);

    impl Fake {
        fn ask(&self, key: &str) -> Result<Vec<String>, String> {
            match self.0.get(key) {
                Some(Ok(records)) => Ok(records.iter().map(|record| record.to_string()).collect()),
                Some(Err(why)) => Err(why.to_string()),
                None => Ok(Vec::new()),
            }
        }
    }

    impl Resolver for Fake {
        fn txt(&self, name: &str) -> Result<Vec<String>, String> {
            self.ask(name)
        }

        fn cname(&self, name: &str) -> Result<Option<String>, String> {
            Ok(self.ask(&format!("CNAME {name}"))?.into_iter().next())
        }

        fn mx(&self, name: &str) -> Result<Vec<String>, String> {
            self.ask(&format!("MX {name}"))
        }
    }

    fn states(checks: &[DomainRecord]) -> Vec<(&str, Verdict)> {
        checks
            .iter()
            .map(|check| (check.kind, check.verdict.clone()))
            .collect()
    }

    fn generic(domain: &str, selectors: &[&str], resolver: &dyn Resolver) -> Vec<DomainRecord> {
        domain_checks(domain, selectors, &Sender::Generic, resolver)
    }

    #[test]
    fn a_domain_with_its_records_in_place_passes() {
        let fake = Fake(BTreeMap::from([
            (
                "notes.example",
                Ok(vec![
                    "google-site-verification=x",
                    "v=spf1 include:amazonses.com ~all",
                ]),
            ),
            (
                "resend._domainkey.notes.example",
                Ok(vec!["p=MIGfMA0GCSqGSIb3DQEB"]),
            ),
            (
                "_dmarc.notes.example",
                Ok(vec!["v=DMARC1; p=reject; rua=mailto:d@notes.example"]),
            ),
        ]));
        let checks = generic("notes.example", &["resend"], &fake);
        assert_eq!(
            states(&checks),
            [
                ("SPF", Verdict::Passes),
                ("DKIM", Verdict::Passes),
                ("DMARC", Verdict::Passes)
            ]
        );
        let Reply::Done { data, .. } =
            check_domain("notes.example", &["resend"], &Sender::Generic, &fake)
        else {
            panic!("a screen");
        };
        assert!(data.to_line().contains("\"passed\":true"));
        assert!(data.to_line().contains("\"provider\":null"));
    }

    #[test]
    fn each_missing_or_weak_record_says_what_to_add() {
        let fake = Fake(BTreeMap::from([
            ("notes.example", Ok(vec!["v=spf1 +all"])),
            ("_dmarc.notes.example", Ok(vec!["v=DMARC1; p=none"])),
        ]));
        let checks = generic("notes.example", &[], &fake);
        assert_eq!(
            states(&checks),
            [
                ("SPF", Verdict::Fails),
                ("DKIM", Verdict::Unchecked),
                ("DMARC", Verdict::Alert)
            ]
        );
        assert_eq!(
            checks[0].problem.as_deref(),
            Some("SPF lets any server send as this domain (`+all`)")
        );
        let none = generic("bare.example", &["s1"], &Fake(BTreeMap::new()));
        assert_eq!(
            states(&none),
            [
                ("SPF", Verdict::Fails),
                ("DKIM", Verdict::Fails),
                ("DMARC", Verdict::Fails)
            ]
        );
        assert_eq!(
            none[2].next.as_deref(),
            Some(
                "Add a TXT record at `_dmarc.bare.example`: `v=DMARC1; p=quarantine; rua=mailto:dmarc@bare.example`"
            )
        );
        let two = Fake(BTreeMap::from([
            (
                "two.example",
                Ok(vec!["v=spf1 -all", "v=spf1 include:x.example -all"]),
            ),
            ("s1._domainkey.two.example", Ok(vec!["v=DKIM1; k=rsa; p="])),
            (
                "_dmarc.two.example",
                Ok(vec!["v=DMARC1; rua=mailto:x@two.example"]),
            ),
        ]));
        let checks = generic("two.example", &["s1"], &two);
        assert_eq!(
            checks
                .iter()
                .map(|check| check.problem.clone().unwrap_or_default())
                .collect::<Vec<_>>(),
            [
                "2 SPF records at `two.example`; receivers read that as none",
                "The DKIM key at `s1._domainkey.two.example` is revoked (`p=` is empty)",
                "DMARC names no policy (`p=`)"
            ]
        );
    }

    #[test]
    fn too_many_lookups_and_a_failed_lookup_are_reported() {
        let many = format!("v=spf1 {} -all", "include:a.example ".repeat(11));
        let fake = Fake(BTreeMap::from([
            ("notes.example", Ok(vec![many.leak() as &str])),
            (
                "_dmarc.notes.example",
                Err("the name server didn't answer: timed out"),
            ),
        ]));
        let checks = generic("notes.example", &[], &fake);
        assert_eq!(
            checks[0].problem.as_deref(),
            Some("SPF needs at least 11 DNS lookups; receivers stop at 10")
        );
        assert_eq!(checks[2].verdict, Verdict::Unchecked);
        assert_eq!(
            checks[2].problem.as_deref(),
            Some(
                "DMARC's record at `_dmarc.notes.example` couldn't be looked up: the name server didn't answer: timed out"
            )
        );
    }

    #[test]
    fn the_screen_draws_each_record_and_its_fix() {
        let fake = Fake(BTreeMap::from([(
            "_dmarc.notes.example",
            Ok(vec!["v=DMARC1; p=none"]),
        )]));
        let plain = plain(check_domain("notes.example", &[], &Sender::Generic, &fake));
        assert!(
            plain.contains("failed: No SPF record at `notes.example`"),
            "{plain}"
        );
        assert!(plain.contains("alert: DMARC only monitors"), "{plain}");
        assert!(plain.contains("can't predict whether Gmail"), "{plain}");
    }

    fn plain(reply: Reply) -> String {
        let Reply::Done {
            text: crate::run::Text::Screen(screen),
            ..
        } = reply
        else {
            panic!("a screen");
        };
        screen.render(&jadpo_term::Style::new(jadpo_term::Mode::Plain))
    }

    /// Resend's package's records, as `provides/email.jadpo` declares
    /// them.
    fn resend() -> Sender {
        Sender::Provider(Provider {
            name: "Resend".to_string(),
            connection: "mail".to_string(),
            records: DomainRecords {
                spf: Some(SpfRecord {
                    at: Some("send".to_string()),
                    include: "amazonses.com".to_string(),
                }),
                dkim: Some(DkimRecords {
                    selectors: vec!["resend".to_string()],
                    cname: None,
                }),
                return_path: Some(ReturnPath {
                    at: "send".to_string(),
                    points_to: PointsTo::Mx("feedback-smtp.*.amazonses.com".to_string()),
                }),
            },
        })
    }

    /// A provider that keeps the keys, signs with a selector of each
    /// account's own and takes bounces through a `CNAME`.
    fn postbox() -> Sender {
        Sender::Provider(Provider {
            name: "Postbox".to_string(),
            connection: "postbox".to_string(),
            records: DomainRecords {
                spf: None,
                dkim: Some(DkimRecords {
                    selectors: vec!["*pb".to_string()],
                    cname: Some("*.dkim.postbox.example".to_string()),
                }),
                return_path: Some(ReturnPath {
                    at: "pb-bounces".to_string(),
                    points_to: PointsTo::Cname("pb.postbox.example".to_string()),
                }),
            },
        })
    }

    /// Resend's records, all in place.
    fn resend_in_place() -> BTreeMap<&'static str, Result<Vec<&'static str>, &'static str>> {
        BTreeMap::from([
            (
                "send.notes.example",
                Ok(vec!["v=spf1 include:amazonses.com ~all"]),
            ),
            (
                "MX send.notes.example",
                Ok(vec!["feedback-smtp.eu-west-1.amazonses.com"]),
            ),
            (
                "resend._domainkey.notes.example",
                Ok(vec!["p=MIGfMA0GCSqGSIb3DQEB"]),
            ),
            ("_dmarc.notes.example", Ok(vec!["v=DMARC1; p=quarantine"])),
        ])
    }

    /// The provider's own records replace the generic ones: SPF where its
    /// bounces go, its selector, its return path, and alignment.
    #[test]
    fn a_provider_s_own_records_in_place_pass() {
        let fake = Fake(resend_in_place());
        let checks = domain_checks("notes.example", &[], &resend(), &fake);
        assert_eq!(
            checks
                .iter()
                .map(|check| (check.kind, check.at.as_str(), check.verdict.clone()))
                .collect::<Vec<_>>(),
            [
                ("SPF", "send.notes.example", Verdict::Passes),
                ("DKIM", "resend._domainkey.notes.example", Verdict::Passes),
                ("return path", "send.notes.example", Verdict::Passes),
                ("DMARC", "_dmarc.notes.example", Verdict::Passes),
                ("alignment", "_dmarc.notes.example", Verdict::Passes),
            ]
        );
        let reply = check_domain("notes.example", &[], &resend(), &fake);
        let Reply::Done { data, .. } = &reply else {
            panic!("a screen");
        };
        let line = data.to_line();
        assert!(line.contains("\"passed\":true"), "{line}");
        assert!(line.contains("\"provider\":\"Resend\""), "{line}");
        let plain = plain(reply);
        assert!(plain.contains("Resend's records"), "{plain}");
        assert!(
            plain.contains(
                "Resend's own records, as the `mail` connection's package declares them."
            ),
            "{plain}"
        );
    }

    /// Each missing or wrong record of the provider's says exactly which
    /// record to add.
    #[test]
    fn a_provider_s_missing_record_names_the_record_to_add() {
        let bare = domain_checks("notes.example", &[], &resend(), &Fake(BTreeMap::new()));
        assert_eq!(
            bare.iter()
                .filter_map(|check| check.next.as_deref())
                .collect::<Vec<_>>(),
            [
                "Add a TXT record at `send.notes.example`: `v=spf1 include:amazonses.com ~all`",
                "Add a TXT record at `resend._domainkey.notes.example` holding the key on Resend's domain page: `p=<key>`",
                "Add an MX record at `send.notes.example` pointing to `feedback-smtp.*.amazonses.com`, with `*` as Resend's set-up page gives it",
                "Add a TXT record at `_dmarc.notes.example`: `v=DMARC1; p=quarantine; rua=mailto:dmarc@notes.example`",
            ]
        );
        // With no DMARC record, alignment isn't read.
        assert_eq!(bare[4].verdict, Verdict::Unchecked);
        let mut wrong = resend_in_place();
        wrong.insert(
            "send.notes.example",
            Ok(vec!["v=spf1 include:_spf.google.com -all"]),
        );
        wrong.insert("MX send.notes.example", Ok(vec!["mx.other.example"]));
        let checks = domain_checks("notes.example", &[], &resend(), &Fake(wrong));
        assert_eq!(
            (checks[0].problem.as_deref(), checks[0].next.as_deref()),
            (
                Some("SPF at `send.notes.example` doesn't include Resend's servers"),
                Some(
                    "Add `include:amazonses.com` to the record at `send.notes.example`, before its `-all`"
                )
            )
        );
        assert_eq!(
            (
                checks[2].record.as_deref(),
                checks[2].problem.as_deref(),
                checks[2].next.as_deref()
            ),
            (
                Some("MX mx.other.example"),
                Some("`send.notes.example` points to `mx.other.example`, not to Resend"),
                Some(
                    "Change it to an MX record at `send.notes.example` pointing to `feedback-smtp.*.amazonses.com`, with `*` as Resend's set-up page gives it"
                )
            )
        );
    }

    /// A selector that differs by account is checked once `--selector`
    /// gives it, as a `CNAME` to the provider's keys; a return path may be
    /// a `CNAME` too.
    #[test]
    fn a_selector_of_the_account_s_own_needs_selector() {
        let fake = Fake(BTreeMap::from([
            (
                "notes.example",
                Ok(vec!["v=spf1 include:spf.postbox.example -all"]),
            ),
            (
                "CNAME 2024pb._domainkey.notes.example",
                Ok(vec!["2024pb.dkim.postbox.example"]),
            ),
            (
                "CNAME pb-bounces.notes.example",
                Ok(vec!["pb.postbox.example"]),
            ),
            ("_dmarc.notes.example", Ok(vec!["v=DMARC1; p=reject"])),
        ]));
        let unasked = domain_checks("notes.example", &[], &postbox(), &fake);
        assert_eq!(
            states(&unasked),
            [
                ("SPF", Verdict::Passes),
                ("DKIM", Verdict::Unchecked),
                ("return path", Verdict::Passes),
                ("DMARC", Verdict::Passes),
                ("alignment", Verdict::Passes),
            ]
        );
        assert_eq!(
            (unasked[1].problem.as_deref(), unasked[1].next.as_deref()),
            (
                Some("Postbox signs with a selector of its own for each domain, `*pb`"),
                Some(
                    "Run again with `--selector <name>`, the selector on Postbox's DKIM set-up page"
                )
            )
        );
        let asked = domain_checks("notes.example", &["2024pb", "extra"], &postbox(), &fake);
        assert_eq!(
            asked
                .iter()
                .map(|check| (check.at.as_str(), check.verdict.clone()))
                .collect::<Vec<_>>()[1..3],
            [
                ("2024pb._domainkey.notes.example", Verdict::Passes),
                // A selector no pattern takes is read as any key.
                ("extra._domainkey.notes.example", Verdict::Fails),
            ]
        );
        assert_eq!(
            asked[1].record.as_deref(),
            Some("CNAME 2024pb.dkim.postbox.example")
        );
        let missing = domain_checks("notes.example", &["2025pb"], &postbox(), &fake);
        assert_eq!(
            missing[1].next.as_deref(),
            Some(
                "Add a CNAME record at `2025pb._domainkey.notes.example` pointing to `*.dkim.postbox.example`, with `*` as Postbox's set-up page gives it"
            )
        );
    }

    /// Strict SPF alignment stops a return path under the domain aligning;
    /// with DKIM aligned the mail still passes, so it is an alert.
    #[test]
    fn strict_alignment_is_read_against_the_provider_s_return_path() {
        let mut strict = resend_in_place();
        strict.insert(
            "_dmarc.notes.example",
            Ok(vec!["v=DMARC1; p=reject; aspf=s"]),
        );
        let checks = domain_checks("notes.example", &[], &resend(), &Fake(strict.clone()));
        assert_eq!(checks[4].verdict, Verdict::Alert);
        assert_eq!(
            checks[4].problem.as_deref(),
            Some(
                "`aspf=s` keeps SPF from aligning: Resend's return path is `send.notes.example`, under `notes.example`"
            )
        );
        let Sender::Provider(mut unsigned) = resend() else {
            panic!("a provider");
        };
        unsigned.records.dkim = None;
        let checks = domain_checks(
            "notes.example",
            &[],
            &Sender::Provider(unsigned),
            &Fake(strict),
        );
        assert_eq!(
            (
                checks.last().map(|check| check.verdict.clone()),
                checks.last().and_then(|check| check.next.as_deref())
            ),
            (
                Some(Verdict::Fails),
                Some(
                    "Remove `aspf=s` from the record at `_dmarc.notes.example`, so `send.notes.example` aligns with `notes.example`"
                )
            )
        );
    }

    /// A package declaring no records, or an app that can't be read, says
    /// so beside the generic checks.
    #[test]
    fn the_screen_says_when_the_provider_s_records_weren_t_checked() {
        let fake = Fake(BTreeMap::new());
        let undeclared = plain(check_domain(
            "notes.example",
            &[],
            &Sender::Undeclared("Postbox".to_string()),
            &fake,
        ));
        assert!(
            undeclared.contains("Postbox's package declares no records of its own"),
            "{undeclared}"
        );
        let unread = plain(check_domain("notes.example", &[], &Sender::Unread, &fake));
        assert!(
            unread.contains(
                "The project has errors, so the records its mail provider needs weren't checked"
            ),
            "{unread}"
        );
    }

    #[test]
    fn a_pattern_s_star_stands_for_what_differs() {
        assert!(matches(
            "feedback-smtp.*.amazonses.com",
            "feedback-smtp.us-east-1.amazonses.com."
        ));
        assert!(matches("*pb", "20230601pb"));
        assert!(!matches("*pb", "pb"));
        assert!(!matches(
            "feedback-smtp.*.amazonses.com",
            "feedback-smtp.amazonses.com"
        ));
        assert!(matches("PB.Postbox.example", "pb.postbox.example"));
    }
}
