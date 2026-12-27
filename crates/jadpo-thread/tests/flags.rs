//! OpenThread's flags (area 11, "Where Thread runs"; chunk MT12): this
//! checkout compiles it as `jadpo build` does for a deployable.

#[test]
fn the_checkouts_flags_are_a_deployables() {
    let config = include_str!("../../../.cargo/config.toml");
    let flags = config
        .lines()
        .find_map(|line| line.strip_prefix("CXXFLAGS = \""))
        .and_then(|line| line.strip_suffix('"'));
    assert_eq!(flags, Some(jadpo_std::matter::OPENTHREAD_FLAGS));
}
