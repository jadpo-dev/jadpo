//! A component's script, read without running it (area 22, "An app's own
//! components"): what it may use, and that its text and comments are never
//! taken for code, nor its code for text.

use jadpo_check::journeys::components::script::{ScriptRead, read};

fn script(text: &str) -> ScriptRead {
    read("lanes.js", text, &["move"], &["wide"])
}

/// A script whose `start` does `body`, with what the declaration lists
/// used.
fn doing(body: &str) -> Vec<String> {
    let text = format!(
        "function start(el, {{ data, words, settings, call }}) {{\n  if (settings.wide) call.move({{}});\n  {body}\n}}\n"
    );
    said(&script(&text))
}

fn said(read: &ScriptRead) -> Vec<String> {
    read.problems.iter().map(|p| p.message.clone()).collect()
}

const NONE: [String; 0] = [];

#[test]
fn an_ordinary_script_has_no_problems() {
    for body in [
        "const lanes = [...el.querySelectorAll('[data-lane]')];",
        "el.textContent = words.help; el.title = words.picked({ card: 'x' });",
        "el.addEventListener('keydown', (event) => { event.preventDefault(); });",
        "window.addEventListener('resize', draw); return () => window.removeEventListener('resize', draw);",
        "const half = el.offsetWidth / 2 / 3; const re = /[/'\"]+/g; if (half) /fetch/.test('fetch');",
        "let n = 1; n++ / 2; const s = `a ${data[0].title + `${n}`} fetch`;",
        "// fetch('x')\n  /* fetch('x') */",
        "const text = 'fetch it, then eval'; const more = \"it's \\\" open\";",
        "const place = data.location; el.open = true; const o = { location: 1, history: 2, open: 3 };",
        "card.open(); draw.call(el, 1); [1].map((x) => x);",
        "function open() {}",
    ] {
        assert_eq!(doing(body), NONE, "{body}");
    }
}

#[test]
fn a_component_leaves_these_alone() {
    for (body, name) in [
        ("fetch('/api');", "fetch"),
        ("window.fetch('/api');", "fetch"),
        ("window['fetch']('/api');", "fetch"),
        ("window?.['fe\\x74ch']('/api');", "fetch"),
        ("window[`fetch`]('/api');", "fetch"),
        ("new XMLHttpRequest();", "XMLHttpRequest"),
        ("navigator.sendBeacon('/x');", "sendBeacon"),
        ("import('/x.js');", "import"),
        ("eval('1');", "eval"),
        ("el.innerHTML = data.title;", "innerHTML"),
        ("el['innerHTML'] = data.title;", "innerHTML"),
        ("document.write('x');", "write"),
        ("location = 'https://a.example';", "location"),
        ("window.location.href = '/x';", "location"),
        ("document?.location.assign('/x');", "location"),
        ("open('https://a.example');", "open"),
        ("window.open('https://a.example');", "open"),
        ("window?.['open']('https://a.example');", "open"),
        ("window.parent.postMessage(1);", "postMessage"),
        ("new BroadcastChannel('x');", "BroadcastChannel"),
        ("localStorage.x = 1;", "localStorage"),
        ("window.sessionStorage.x = 1;", "sessionStorage"),
        ("indexedDB.open('x');", "indexedDB"),
        ("document.cookie = 'a=b';", "cookie"),
        ("new Image().src = 'https://a.example';", "Image"),
        ("history.back();", "history"),
        ("jadpo.refresh();", "jadpo"),
        ("const s = `${fetch('/x')}`;", "fetch"),
        ("const a = 6 / 2; fetch('/x'); // /", "fetch"),
        ("if (a) /'/.test(b); fetch('/x'); //'", "fetch"),
        ("// a line\u{2028}fetch('/x');", "fetch"),
    ] {
        assert_eq!(
            doing(body),
            [format!("A component can't use `{name}`")],
            "{body}"
        );
    }
}

#[test]
fn the_window_is_never_passed_on() {
    for (body, name) in [
        ("const w = window;", "window"),
        ("window[name]();", "window"),
        ("draw(globalThis);", "globalThis"),
    ] {
        assert_eq!(
            doing(body),
            [format!("`{name}` is used without naming a part of it")],
            "{body}"
        );
    }
}

#[test]
fn a_script_that_cant_be_read_is_refused() {
    for (body, message) in [
        ("const a = 'x", "This text is never closed"),
        ("const a = `x", "This text is never closed"),
        ("/* x", "This comment is never closed"),
        ("a(];", "This closes nothing"),
        ("a(", "This closes nothing"),
        ("const a = /x", "This regular expression is never closed"),
        ("<!-- x", "A browser reads this as a comment"),
        ("\\u0066etch('/x');", "A name is written with an escape"),
        (
            "const n = {} / 2;",
            "`/` after `}` can be a division or a regular expression",
        ),
    ] {
        assert_eq!(doing(body), [message], "{body}");
    }
    assert_eq!(
        said(&script("function start(el) {")),
        ["This is never closed"]
    );
}

#[test]
fn start_says_what_it_is_given() {
    let none = |text: &str| said(&read("lanes.js", text, &[], &[]));
    assert_eq!(none("function start(el) {}"), NONE);
    assert_eq!(none("function start(el, { data, }) {}"), NONE);
    assert_eq!(none("const x = 1;\nfunction start() {}"), NONE);
    assert_eq!(none(""), ["The script has no `function start`"]);
    assert_eq!(
        none("const start = () => {};"),
        ["The script has no `function start`"]
    );
    assert_eq!(
        none("{ function start(el) {} }"),
        ["The script has no `function start`"]
    );
    assert_eq!(
        none("function start() {}\nfunction start() {}"),
        ["The script has more than one `start`"]
    );
    assert_eq!(none("async function start(el) {}"), ["`start` is `async`"]);
    let shape = "`start` takes its element, then what it is given in `{ }`";
    for text in [
        "function start(el, given) {}",
        "function start(el, { data: d }) {}",
        "function start(el, { data = 1 }) {}",
        "function start(el, { ...all }) {}",
        "function start(el, { data }, more) {}",
        "function start({ data }) {}",
    ] {
        assert_eq!(none(text), [shape], "{text}");
    }
    assert_eq!(
        none("function start(el, { dat }) {}"),
        ["`start` isn't given `dat`"]
    );
}

#[test]
fn a_script_uses_what_its_declaration_lists() {
    assert_eq!(
        doing("call.mvoe({});"),
        ["The component's `calls:` has no `mvoe`"]
    );
    assert_eq!(
        doing("el.x = settings?.narrow;"),
        ["The component's `settings:` has no `narrow`"]
    );
    for (body, name) in [
        ("const { move } = call;", "call"),
        ("call['move']({});", "call"),
        ("draw(words);", "words"),
        ("function draw(words) {}", "words"),
    ] {
        assert_eq!(
            doing(body),
            [format!("`{name}` is used without naming one of them")],
            "{body}"
        );
    }
    assert_eq!(
        said(&script("function start(el) {}")),
        [
            "The script never uses `call.move`",
            "The script never uses `settings.wide`"
        ]
    );
}

#[test]
fn it_says_which_words_and_classes_it_uses() {
    let read = script(
        "function start(el, { words, settings, call }) {\n  settings.wide; call.move();\n  el.title = words.help;\n  el.textContent = words.picked({ card: 1 });\n  el.classList.add('is-picked');\n}\n",
    );
    assert_eq!(said(&read), NONE);
    assert!(!read.data);
    let words: Vec<(&str, bool)> = read
        .words
        .iter()
        .map(|word| (word.name.as_str(), word.filled))
        .collect();
    assert_eq!(words, [("help", false), ("picked", true)]);
    assert_eq!(read.texts, ["is-picked"]);
}
