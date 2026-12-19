use std::path::Path;

use soll_core::vfs::MemoryFs;
use soll_resolver::tsconfig::parse_tsconfig_paths;

#[test]
fn tsconfig_with_comments_and_trailing_commas_parses() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
  "compilerOptions": {
    // line comment
    "baseUrl": "./src//lib", /* block comment */
    "paths": {
      "@app/*": ["./app/*",],
    },
  },
}"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert_eq!(result.base_url, Path::new("/repo/src/lib"));
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.paths[0].1, vec!["./app/*"]);
}

#[test]
fn extended_tsconfig_with_comments_parses() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/base.json",
        "{\n  // shared\n  \"compilerOptions\": { \"paths\": { \"@x/*\": [\"./x/*\"] } }\n}",
    );
    fs.add_file(
        "/repo/tsconfig.json",
        "{ \"extends\": \"./base.json\", /* c */ \"compilerOptions\": {}, }",
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert_eq!(result.paths.len(), 1);
}
