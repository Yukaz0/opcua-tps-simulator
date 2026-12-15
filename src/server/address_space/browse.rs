use std::collections::BTreeSet;
use std::sync::PoisonError;

use ua_wire::services::{
    BrowseDescription, BrowsePath, BrowsePathResult, BrowsePathTarget, BrowseResult,
    ReferenceDescription,
};
use ua_wire::{ExpandedNodeId, Identifier, LocalizedText, NodeId, QualifiedName, StatusCode};

use super::FOLDER_PREFIX;
use crate::state::Shared;

pub fn browse_node(shared: &Shared, desc: &BrowseDescription, max_refs: u32) -> BrowseResult {
    let app = shared.lock();
    let limit = if max_refs == 0 {
        500
    } else {
        max_refs as usize
    };
    let mut refs = Vec::new();

    if let Some(id) = desc.node_id.ns0_numeric() {
        match id {
            84 => {
                refs.push(folder_ref(NodeId::numeric(0, 85), 0, "Objects"));
                refs.push(folder_ref(NodeId::numeric(0, 86), 0, "Types"));
                refs.push(folder_ref(NodeId::numeric(0, 87), 0, "Views"));
            }
            85 => {
                let mut folders: BTreeSet<String> = app.config.folders.iter().cloned().collect();
                for p in &app.config.points {
                    folders.insert(p.data.folder.clone());
                }
                for folder in folders {
                    refs.push(folder_ref(
                        NodeId::string(2, format!("{FOLDER_PREFIX}{folder}")),
                        2,
                        &folder,
                    ));
                }
                let bulk_len = app
                    .bulk
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .values
                    .len();
                if bulk_len > 0 {
                    refs.push(folder_ref(
                        NodeId::string(2, format!("{FOLDER_PREFIX}TPS_Bulk")),
                        2,
                        "TPS_Bulk",
                    ));
                }
                refs.push(folder_ref(NodeId::numeric(0, 2253), 0, "Server"));
            }
            2253 => {
                refs.push(var_ref(
                    NodeId::numeric(0, 2254),
                    0,
                    "ServerArray",
                    "ServerArray",
                ));
                refs.push(var_ref(
                    NodeId::numeric(0, 2255),
                    0,
                    "NamespaceArray",
                    "NamespaceArray",
                ));
                refs.push(var_ref(
                    NodeId::numeric(0, 2256),
                    0,
                    "ServerStatus",
                    "ServerStatus",
                ));
            }
            _ => {}
        }
    } else if desc.node_id.namespace == 2 {
        if let Identifier::String(s) = &desc.node_id.identifier {
            if let Some(folder) = s.strip_prefix(FOLDER_PREFIX) {
                if folder == "TPS_Bulk" {
                    let slab = app.bulk.read().unwrap_or_else(PoisonError::into_inner);
                    for i in 0..slab.values.len().min(limit) {
                        let name = format!("TPS_{}", i + 1);
                        refs.push(var_ref(
                            NodeId::numeric(2, slab.ioa_base + i as u32),
                            2,
                            &name,
                            &name,
                        ));
                    }
                } else {
                    for p in &app.config.points {
                        if p.data.folder == folder {
                            refs.push(var_ref(
                                NodeId::string(p.data.namespace, p.data.tag.clone()),
                                p.data.namespace,
                                &p.data.tag,
                                &p.data.name,
                            ));
                        }
                    }
                }
            }
        }
    }

    refs.truncate(limit);
    BrowseResult {
        status_code: StatusCode::GOOD,
        continuation_point: None,
        references: refs,
    }
}

#[must_use]
pub fn translate_paths(shared: &Shared, paths: &[BrowsePath]) -> Vec<BrowsePathResult> {
    paths
        .iter()
        .map(|bp| {
            let mut current = bp.starting_node.clone();
            for elem in &bp.relative_path.elements {
                let res = browse_node(
                    shared,
                    &BrowseDescription {
                        node_id: current,
                        browse_direction: 0,
                        reference_type_id: NodeId::NULL,
                        include_subtypes: true,
                        node_class_mask: 0,
                        result_mask: 0,
                    },
                    0,
                );
                let found = res.references.into_iter().find(|r| {
                    r.browse_name.name == elem.target_name.name
                        && (elem.target_name.namespace == 0
                            || r.browse_name.namespace == elem.target_name.namespace)
                });
                match found {
                    Some(r) => current = r.node_id.node_id,
                    None => {
                        return BrowsePathResult {
                            status_code: StatusCode::BAD_NODE_ID_UNKNOWN,
                            targets: Vec::new(),
                        };
                    }
                }
            }
            BrowsePathResult {
                status_code: StatusCode::GOOD,
                targets: vec![BrowsePathTarget {
                    target_id: ExpandedNodeId {
                        node_id: current,
                        ..ExpandedNodeId::default()
                    },
                    remaining_path_index: u32::MAX,
                }],
            }
        })
        .collect()
}

fn folder_ref(node: NodeId, ns: u16, name: &str) -> ReferenceDescription {
    ReferenceDescription {
        reference_type_id: NodeId::numeric(0, 35),
        is_forward: true,
        node_id: ExpandedNodeId {
            node_id: node,
            ..ExpandedNodeId::default()
        },
        browse_name: QualifiedName {
            namespace: ns,
            name: name.to_owned(),
        },
        display_name: LocalizedText::new(name),
        node_class: 1,
        type_definition: ExpandedNodeId {
            node_id: NodeId::numeric(0, 61),
            ..ExpandedNodeId::default()
        },
    }
}

fn var_ref(node: NodeId, ns: u16, browse: &str, display: &str) -> ReferenceDescription {
    ReferenceDescription {
        reference_type_id: NodeId::numeric(0, 47),
        is_forward: true,
        node_id: ExpandedNodeId {
            node_id: node,
            ..ExpandedNodeId::default()
        },
        browse_name: QualifiedName {
            namespace: ns,
            name: browse.to_owned(),
        },
        display_name: LocalizedText::new(display),
        node_class: 2,
        type_definition: ExpandedNodeId {
            node_id: NodeId::numeric(0, 63),
            ..ExpandedNodeId::default()
        },
    }
}
