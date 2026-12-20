use std::path::Path;

use soll_core::vfs::MemoryFs;
use soll_resolver::tsconfig::InlineTypeImportCache;

#[test]
fn inline_type_import_cache_answers_each_directory_from_its_nearest_tsconfig() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/tsconfig.json", "{}");
    fs.add_file(
        "/p/pkg/tsconfig.json",
        r#"{"compilerOptions":{"verbatimModuleSyntax":true}}"#,
    );
    let mut cache = InlineTypeImportCache::default();
    let mut keeps = |path: &str| cache.keeps_inline_type_imports(Path::new(path), &fs);

    assert!(keeps("/p/pkg/deep/b.ts"));
    assert!(!keeps("/p/src/x/b.ts"));
    assert!(!keeps("/p/src/a.ts"));
    assert!(keeps("/p/pkg/a.ts"));
    assert!(!keeps("/p/other/c.ts"));
    assert!(!keeps("/q/c.ts"));
    assert!(keeps("/p/pkg/deep/b.ts"));
    assert!(!keeps("/p/src/x/b.ts"));
}
