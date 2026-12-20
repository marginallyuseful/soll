use soll_core::annotations::Annotations;
use soll_core::category::{FileCategory, Language};
use soll_core::ids::FileId;
use soll_core::interner::InternId;
use soll_core::path::RootRelativePath;
use soll_core::selector::FactSelector;
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_parser::types::ParsedFile;

const FACT_COUNT: u32 = 200;

fn fact(intern_id: u32, content: &str) -> FileFact {
    let file_id = FileId::new(InternId(intern_id));
    FileFact {
        file_id,
        path: RootRelativePath::new(format!("src/file{intern_id}.ts")),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash::from_bytes(content.as_bytes()),
        parsed: ParsedFile {
            file_id,
            imports: vec![],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    }
}

fn insertion_order() -> Vec<u32> {
    (0..FACT_COUNT)
        .map(|position| (position * 77 + 13) % FACT_COUNT)
        .collect()
}

fn filled_map() -> FactsMap {
    let mut map = FactsMap::new();
    for intern_id in insertion_order() {
        map.insert(fact(intern_id, "first"));
    }
    map
}

#[test]
fn deterministic_facts_map_iterates_in_insertion_order() {
    let map = filled_map();

    let iterated: Vec<u32> = map.iter().map(|(file_id, _)| file_id.0 .0).collect();

    assert_eq!(iterated, insertion_order());
}

#[test]
fn deterministic_facts_map_selects_in_insertion_order() {
    let map = filled_map();

    let selected: Vec<u32> = map
        .select(&FactSelector::new())
        .iter()
        .map(|fact| fact.file_id.0 .0)
        .collect();

    assert_eq!(selected, insertion_order());
}

#[test]
fn deterministic_facts_map_keeps_position_when_fact_is_replaced() {
    let mut map = filled_map();
    let replaced = insertion_order()[5];

    map.insert(fact(replaced, "second"));

    let iterated: Vec<u32> = map.iter().map(|(file_id, _)| file_id.0 .0).collect();
    assert_eq!(iterated, insertion_order());
    assert_eq!(map.len(), FACT_COUNT as usize);
    assert_eq!(
        map.get(FileId::new(InternId(replaced)))
            .map(|fact| &fact.content_hash),
        Some(&ContentHash::from_bytes(b"second"))
    );
}
