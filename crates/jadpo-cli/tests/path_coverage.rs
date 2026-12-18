//! Path coverage in `jadpo test` (area 17, "Coverage by path"; chunk
//! E1b). Area 16's lobby, with route tests welcoming Ada Lovelace twice,
//! Grace Hopper once and refusing nobody: the footer counts the three ways
//! through the app its tests took, `--full` lists each under its route
//! with how it was answered, the tests that took it and its key, and
//! `--json --full` gives the same, each number one `jadpo path dev`
//! draws. The tests the compiler generates for the route take none, since
//! their answers are given in place of what the route runs. The
//! differential run compares these paths across both executors, as it
//! does every route test's (`compiled.rs`).

use serde_json::Value;

use super::http::tempdir;
use super::path_ids::{APPLICATION, jadpo, project_at};

/// The route tests beside the lobby's routes.
const TESTS: &str = "use lobby/types { Doorbell }

test \"welcomes Ada back\" {
    var response: Response = request {
        method: HttpMethod.post
        path: \"/lobby\"
        input: Doorbell {
            name: \"Ada Lovelace\"
        }
    }
    assert response.status == 200
}

test \"welcomes Ada back again\" {
    var response: Response = request {
        method: HttpMethod.post
        path: \"/lobby\"
        input: Doorbell {
            name: \"Ada Lovelace\"
        }
    }
    assert response.status == 200
}

test \"greets a new guest by name\" {
    var response: Response = request {
        method: HttpMethod.post
        path: \"/lobby\"
        input: Doorbell {
            name: \"Grace Hopper\"
        }
    }
    assert response.status == 200
}

test \"refuses nobody\" {
    var response: Response = request {
        method: HttpMethod.post
        path: \"/lobby\"
        input: Doorbell {
            name: \"Nemo\"
        }
    }
    assert response.code == \"no_guest\"
}
";

/// The lobby with its route tests.
fn lobby() -> tempdir::Dir {
    let dir = tempdir::Dir::new("path-coverage");
    project_at(dir.path(), APPLICATION);
    std::fs::write(
        dir.path().join("domains/lobby/routes/lobby.test.jadpo"),
        TESTS,
    )
    .expect("the tests");
    let (code, out, err) = jadpo(dir.path(), &["records", "update"]);
    assert_eq!(code, 0, "{out}{err}");
    dir
}

#[test]
fn the_footer_counts_the_paths_the_tests_took() {
    let dir = lobby();
    let (code, out, err) = jadpo(dir.path(), &["test"]);
    assert_eq!(code, 0, "{out}{err}");
    let footer = out.lines().last().unwrap_or_default();
    assert!(footer.contains("4 route tests"), "{out}");
    assert!(footer.contains("3 paths"), "{out}");
    // A passing run is one line: the paths are counted, not listed.
    assert!(!out.contains("pk_"), "{out}");
}

#[test]
fn full_lists_each_path_under_its_route() {
    let dir = lobby();
    let (code, out, err) = jadpo(dir.path(), &["test", "--full"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("POST /lobby"), "{out}");
    let row = |path: &str| {
        out.lines()
            .find(|line| line.trim_start().starts_with(&format!("{path} ")))
            .unwrap_or_else(|| panic!("no row for path {path}:\n{out}"))
            .to_string()
    };
    // Area 16's numbers for Ada and for nobody.
    let ada = row("2354");
    assert!(ada.contains("200"), "{ada}");
    assert!(ada.contains("welcomes Ada back"), "{ada}");
    assert!(ada.contains("+1 more"), "{ada}");
    assert!(ada.contains("pk_bf714e0857520468"), "{ada}");
    let nobody = row("86");
    assert!(nobody.contains("no_guest"), "{nobody}");
    assert!(nobody.contains("refuses nobody"), "{nobody}");
    assert!(nobody.contains("pk_3df0b27971c13a61"), "{nobody}");
    assert!(out.contains("greets a new guest by name"), "{out}");
}

#[test]
fn json_full_gives_each_path_jadpo_path_draws() {
    let dir = lobby();
    let (code, out, err) = jadpo(dir.path(), &["test", "--json", "--full"]);
    assert_eq!(code, 0, "{out}{err}");
    let document: Value = serde_json::from_str(&out).expect("JSON");
    let data = &document["data"];
    assert_eq!(data["counts"]["paths"], 3, "{data}");
    let paths = data["paths"].as_array().expect("paths");
    assert_eq!(paths.len(), 3, "{data}");
    let ada = paths
        .iter()
        .find(|path| path["path"] == "2354")
        .expect("Ada's path");
    assert_eq!(ada["route"], "POST /lobby");
    assert_eq!(ada["key"], "pk_bf714e0857520468");
    assert_eq!(ada["status"], 200);
    assert_eq!(ada["requests"], 2);
    // Both tests that took it, in the order they ran, which the seed
    // decides.
    let mut tests: Vec<&str> = ada["tests"]
        .as_array()
        .expect("tests")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    tests.sort_unstable();
    assert_eq!(tests, ["welcomes Ada back", "welcomes Ada back again"]);
    let nobody = paths
        .iter()
        .find(|path| path["path"] == "86")
        .expect("nobody's path");
    assert_eq!(nobody["code"], "no_guest");
    // Each number draws, from the number alone.
    for path in paths {
        let number = path["path"].as_str().expect("a number");
        let (code, drawn, err) = jadpo(dir.path(), &["path", "dev", number]);
        assert_eq!(code, 0, "{drawn}{err}");
        assert!(
            drawn.contains(path["key"].as_str().unwrap_or("?")),
            "{drawn}"
        );
    }
    // Without `--full`, the count alone.
    let (_, out, _) = jadpo(dir.path(), &["test", "--json"]);
    let document: Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(document["data"]["counts"]["paths"], 3);
    assert!(document["data"].get("paths").is_none(), "{document}");
}
