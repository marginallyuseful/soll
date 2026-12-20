use std::collections::HashMap;

use soll_core::annotations::{Annotations, TypeTag};
use soll_core::json::to_sorted_value;
use soll_core::{GhaJobInfo, SymbolFlow};
use soll_facts::custom::bun_config::BunTestConfig;
use soll_facts::custom::kotlin_spring_route::SpringRoute;
use soll_facts::custom::non_literal::NonLiteralSpecifier;
use soll_facts::custom::php_exports::PhpDeclaration;
use soll_facts::incomplete_parse::IncompleteParse;
use soll_graph::reducer::builtins::barrel_classifier::BarrelInfo;
use soll_jest_config::types::JestConfig;
use soll_parser::python::{
    PythonModuleMark, PythonPathRef, PythonSite, PythonStringTarget, PythonTestLiteral,
};
use soll_plugin::builtins::generated::collector::GeneratedHeaderAnnotation;
use soll_plugin::builtins::generated::reducer::GeneratedAnnotation;
use soll_resolver::dependency_index::ExternalDependency;
use soll_resolver::kotlin_index::KotlinDeclaration;
use soll_vitest_config::types::{VitestConfig, VitestWorkspace};

/// Decodes every entry in `annotations` into a JSON value, keyed by
/// annotation name.
///
/// Entries whose tag byte is unknown or whose payload fails to deserialise
/// are silently skipped, ensuring forward compatibility when new
/// `TypeTag` variants are added.
pub fn decode_annotations(annotations: &Annotations) -> HashMap<String, serde_json::Value> {
    let mut map = HashMap::new();
    for entry in annotations.raw_entries() {
        let Some((&tag_byte, payload)) = entry.value.split_first() else {
            continue;
        };
        let Some(tag) = TypeTag::from_u8(tag_byte) else {
            continue;
        };
        if let Some(val) = deserialize_by_tag(tag, payload) {
            map.insert(entry.key.clone(), val);
        }
    }
    map
}

/// Deserialises a payload using the type identified by `tag`.
///
/// Adding a new `TypeTag` variant without handling it here is a compile
/// error — ensures new annotation types are never silently dropped.
fn deserialize_by_tag(tag: TypeTag, bytes: &[u8]) -> Option<serde_json::Value> {
    match tag {
        TypeTag::Bool => try_deser::<bool>(bytes),
        TypeTag::U32 => try_deser::<u32>(bytes),
        TypeTag::String => try_deser::<String>(bytes),
        TypeTag::VecString => try_deser::<Vec<String>>(bytes),
        TypeTag::HashMapStringString => try_deser::<HashMap<String, String>>(bytes),
        TypeTag::HashMapStringVecString => try_deser::<HashMap<String, Vec<String>>>(bytes),
        TypeTag::HashMapStringVecU8 => {
            let v: HashMap<String, Vec<u8>> = postcard::from_bytes(bytes).ok()?;
            let hex_map: HashMap<String, String> = v
                .into_iter()
                .map(|(k, raw)| {
                    let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
                    (k, hex)
                })
                .collect();
            to_sorted_value(&hex_map).ok()
        }
        TypeTag::GhaJobInfo => try_deser::<GhaJobInfo>(bytes),
        TypeTag::VecGhaJobInfo => try_deser::<Vec<GhaJobInfo>>(bytes),
        TypeTag::SymbolFlow => try_deser::<SymbolFlow>(bytes),
        TypeTag::BarrelInfo => try_deser::<BarrelInfo>(bytes),
        TypeTag::VecPhpDeclaration => try_deser::<Vec<PhpDeclaration>>(bytes),
        TypeTag::ExternalDependency => try_deser::<ExternalDependency>(bytes),
        TypeTag::GeneratedHeader => try_deser::<GeneratedHeaderAnnotation>(bytes),
        TypeTag::Generated => try_deser::<GeneratedAnnotation>(bytes),
        TypeTag::JestConfig => try_deser::<JestConfig>(bytes),
        TypeTag::VitestConfig => try_deser::<VitestConfig>(bytes),
        TypeTag::VitestWorkspace => try_deser::<VitestWorkspace>(bytes),
        TypeTag::VitestAliases => try_deser::<HashMap<String, String>>(bytes),
        TypeTag::BunConfig => try_deser::<BunTestConfig>(bytes),
        TypeTag::VecSpringRoute => try_deser::<Vec<SpringRoute>>(bytes),
        TypeTag::VecKotlinDeclaration => try_deser::<Vec<KotlinDeclaration>>(bytes),
        TypeTag::VecNonLiteralSpecifier => try_deser::<Vec<NonLiteralSpecifier>>(bytes),
        TypeTag::IncompleteParse => try_deser::<IncompleteParse>(bytes),
        TypeTag::ContentHash8 => {
            let v: [u8; 8] = postcard::from_bytes(bytes).ok()?;
            let hex: String = v.iter().map(|b| format!("{b:02x}")).collect();
            to_sorted_value(&hex).ok()
        }
        TypeTag::VecPythonStringTarget => try_deser::<Vec<PythonStringTarget>>(bytes),
        TypeTag::VecPythonPathRef => try_deser::<Vec<PythonPathRef>>(bytes),
        TypeTag::VecPythonSite => try_deser::<Vec<PythonSite>>(bytes),
        TypeTag::VecPythonTestLiteral => try_deser::<Vec<PythonTestLiteral>>(bytes),
        TypeTag::VecPythonModuleMark => try_deser::<Vec<PythonModuleMark>>(bytes),
        TypeTag::PythonDirectoryDependencies => try_deser::<Vec<String>>(bytes),
        TypeTag::ReadInputDirectoryDependencies => try_deser::<Vec<String>>(bytes),
    }
}

fn try_deser<T>(bytes: &[u8]) -> Option<serde_json::Value>
where
    T: serde::de::DeserializeOwned + serde::Serialize,
{
    let v: T = postcard::from_bytes(bytes).ok()?;
    to_sorted_value(&v).ok()
}
