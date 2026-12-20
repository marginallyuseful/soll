use soll_vitest_config::parse_workspace_json;

#[test]
fn a_json_alias_object_keeps_the_key_order_of_the_file() {
    let value: serde_json::Value = serde_json::from_str(
        r#"[{ "resolve": { "alias": { "@z": "./z", "@a": "./a", "@m": "./m" } } }]"#,
    )
    .unwrap();

    let workspace = parse_workspace_json(&value);

    let finds: Vec<&str> = workspace.inline_projects[0]
        .resolve_aliases
        .iter()
        .map(|alias| alias.find.as_str())
        .collect();
    assert_eq!(finds, ["@z", "@a", "@m"]);
}
