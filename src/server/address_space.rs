use std::collections::BTreeSet;
use std::sync::PoisonError;

use ua_wire::services::{
    attr, BrowseDescription, BrowsePath, BrowsePathResult, BrowsePathTarget, BrowseResult,
    ReadValueId, ReferenceDescription,
};
use ua_wire::{
    DataValue, DateTime, ExpandedNodeId, Identifier, LocalizedText, NodeId, QualifiedName,
    StatusCode, Variant,
};

use crate::model::{Access, Point};
use crate::state::Shared;

const FOLDER_PREFIX: &str = "Folder/";

pub fn read_attribute(shared: &Shared, rv: &ReadValueId) -> DataValue {
    if let Some(dv) = read_ns0(shared, &rv.node_id, rv.attribute_id) {
        return dv;
    }
    let app = shared.lock();
    if rv.node_id.namespace == 2 {
        if let Identifier::String(s) = &rv.node_id.identifier {
            if let Some(folder) = s.strip_prefix(FOLDER_PREFIX) {
                let exists = folder == "TPS_Bulk" || app.config.folders.iter().any(|f| f == folder);
                if exists {
                    return object_attr(rv.node_id.clone(), folder, rv.attribute_id);
                }
            }
        }
        if let Some(point) = app.resolve_node(&rv.node_id) {
            let updated = app
                .updated_at
                .get(&point.id)
                .copied()
                .unwrap_or_else(DateTime::now);
            return point_attr(point, updated, rv.attribute_id);
        }
        if let Some(idx) = app.resolve_bulk_index(&rv.node_id) {
            let slab = app.bulk.read().unwrap_or_else(PoisonError::into_inner);
            let val = slab.values.get(idx).copied().unwrap_or(0.0);
            let ts = slab.updated_at;
            return bulk_attr(idx, val, ts, rv.attribute_id);
        }
    }
    DataValue {
        status: Some(StatusCode::BAD_NODE_ID_UNKNOWN),
        ..DataValue::default()
    }
}

fn read_ns0(shared: &Shared, node: &NodeId, attribute_id: u32) -> Option<DataValue> {
    let id = node.ns0_numeric()?;
    let app = shared.lock();
    let settings = &app.config.settings;
    match id {
        84 => Some(object_attr(node.clone(), "Root", attribute_id)),
        85 => Some(object_attr(node.clone(), "Objects", attribute_id)),
        86 => Some(object_attr(node.clone(), "Types", attribute_id)),
        87 => Some(object_attr(node.clone(), "Views", attribute_id)),
        2253 => Some(object_attr(node.clone(), "Server", attribute_id)),
        2254 => Some(var_attr(
            node.clone(),
            "ServerArray",
            12,
            1,
            Variant::Array {
                type_id: ua_wire::variant::type_id::STRING,
                values: vec![Variant::String(settings.application_uri.clone())],
            },
            attribute_id,
        )),
        2255 => Some(var_attr(
            node.clone(),
            "NamespaceArray",
            12,
            1,
            Variant::Array {
                type_id: ua_wire::variant::type_id::STRING,
                values: vec![
                    Variant::String("http://opcfoundation.org/UA/".to_owned()),
                    Variant::String(settings.application_uri.clone()),
                    Variant::String(settings.namespace_uri.clone()),
                ],
            },
            attribute_id,
        )),
        2256 | 2259 => Some(var_attr(
            node.clone(),
            "State",
            6,
            -1,
            Variant::Int32(0),
            attribute_id,
        )),
        2258 => Some(var_attr(
            node.clone(),
            "CurrentTime",
            13,
            -1,
            Variant::DateTime(DateTime::now()),
            attribute_id,
        )),
        _ => None,
    }
}

fn object_attr(node: NodeId, name: &str, attribute_id: u32) -> DataValue {
    let val = match attribute_id {
        attr::NODE_ID => Variant::NodeId(Box::new(node)),
        attr::NODE_CLASS => Variant::Int32(1),
        attr::BROWSE_NAME => Variant::QualifiedName(Box::new(QualifiedName {
            namespace: 0,
            name: name.to_owned(),
        })),
        attr::DISPLAY_NAME | attr::DESCRIPTION => {
            Variant::LocalizedText(Box::new(LocalizedText::new(name)))
        }
        attr::WRITE_MASK | attr::USER_WRITE_MASK => Variant::UInt32(0),
        _ => {
            return DataValue {
                status: Some(StatusCode::BAD_ATTRIBUTE_ID_INVALID),
                ..DataValue::default()
            };
        }
    };
    DataValue {
        value: Some(val),
        status: Some(StatusCode::GOOD),
        ..DataValue::default()
    }
}

fn var_attr(
    node: NodeId,
    name: &str,
    data_type: u32,
    value_rank: i32,
    value: Variant,
    attribute_id: u32,
) -> DataValue {
    let val = match attribute_id {
        attr::NODE_ID => Variant::NodeId(Box::new(node)),
        attr::NODE_CLASS => Variant::Int32(2),
        attr::BROWSE_NAME => Variant::QualifiedName(Box::new(QualifiedName {
            namespace: 0,
            name: name.to_owned(),
        })),
        attr::DISPLAY_NAME | attr::DESCRIPTION => {
            Variant::LocalizedText(Box::new(LocalizedText::new(name)))
        }
        attr::WRITE_MASK | attr::USER_WRITE_MASK => Variant::UInt32(0),
        attr::VALUE => value,
        attr::DATA_TYPE => Variant::NodeId(Box::new(NodeId::numeric(0, data_type))),
        attr::VALUE_RANK => Variant::Int32(value_rank),
        attr::ACCESS_LEVEL | attr::USER_ACCESS_LEVEL => Variant::Byte(1),
        attr::MINIMUM_SAMPLING_INTERVAL => Variant::Double(0.0),
        attr::HISTORIZING => Variant::Boolean(false),
        _ => {
            return DataValue {
                status: Some(StatusCode::BAD_ATTRIBUTE_ID_INVALID),
                ..DataValue::default()
            };
        }
    };
    DataValue {
        value: Some(val),
        status: Some(StatusCode::GOOD),
        source_timestamp: Some(DateTime::now()),
        server_timestamp: Some(DateTime::now()),
    }
}

fn point_attr(p: &Point, updated: DateTime, attribute_id: u32) -> DataValue {
    let node = NodeId::string(p.data.namespace, p.data.tag.clone());
    let access_byte = match p.data.access {
        Access::ReadOnly => 1u8,
        Access::ReadWrite => 3u8,
    };
    let val = match attribute_id {
        attr::NODE_ID => Variant::NodeId(Box::new(node)),
        attr::NODE_CLASS => Variant::Int32(2),
        attr::BROWSE_NAME => Variant::QualifiedName(Box::new(QualifiedName {
            namespace: p.data.namespace,
            name: p.data.tag.clone(),
        })),
        attr::DISPLAY_NAME => Variant::LocalizedText(Box::new(LocalizedText::new(&p.data.name))),
        attr::DESCRIPTION => Variant::LocalizedText(Box::new(LocalizedText::new(format!(
            "{} ({})",
            p.data.name,
            p.data
                .ioa
                .map_or_else(|| "no IOA".to_owned(), |i| format!("IOA {i}"))
        )))),
        attr::WRITE_MASK | attr::USER_WRITE_MASK => Variant::UInt32(0),
        attr::VALUE => {
            return DataValue {
                value: Some(p.data.value.to_variant(p.data.data_type)),
                status: Some(p.data.quality.status_code()),
                source_timestamp: Some(updated),
                server_timestamp: Some(DateTime::now()),
            };
        }
        attr::DATA_TYPE => Variant::NodeId(Box::new(NodeId::numeric(
            0,
            p.data.data_type.opcua_type_id(),
        ))),
        attr::VALUE_RANK => Variant::Int32(-1),
        attr::ACCESS_LEVEL | attr::USER_ACCESS_LEVEL => Variant::Byte(access_byte),
        attr::MINIMUM_SAMPLING_INTERVAL => Variant::Double(0.0),
        attr::HISTORIZING => Variant::Boolean(false),
        _ => {
            return DataValue {
                status: Some(StatusCode::BAD_ATTRIBUTE_ID_INVALID),
                ..DataValue::default()
            };
        }
    };
    DataValue {
        value: Some(val),
        status: Some(StatusCode::GOOD),
        ..DataValue::default()
    }
}

fn bulk_attr(idx: usize, value: f64, ts: DateTime, attribute_id: u32) -> DataValue {
    let tag = format!("TPS_{}", idx + 1);
    let node = NodeId::string(2, tag.clone());
    let val = match attribute_id {
        attr::NODE_ID => Variant::NodeId(Box::new(node)),
        attr::NODE_CLASS => Variant::Int32(2),
        attr::BROWSE_NAME => Variant::QualifiedName(Box::new(QualifiedName {
            namespace: 2,
            name: tag.clone(),
        })),
        attr::DISPLAY_NAME | attr::DESCRIPTION => {
            Variant::LocalizedText(Box::new(LocalizedText::new(tag)))
        }
        attr::WRITE_MASK | attr::USER_WRITE_MASK => Variant::UInt32(0),
        attr::VALUE => {
            return DataValue {
                value: Some(Variant::Double(value)),
                status: Some(StatusCode::GOOD),
                source_timestamp: Some(ts),
                server_timestamp: Some(DateTime::now()),
            };
        }
        attr::DATA_TYPE => Variant::NodeId(Box::new(NodeId::numeric(0, 11))),
        attr::VALUE_RANK => Variant::Int32(-1),
        attr::ACCESS_LEVEL | attr::USER_ACCESS_LEVEL => Variant::Byte(1),
        attr::MINIMUM_SAMPLING_INTERVAL => Variant::Double(0.0),
        attr::HISTORIZING => Variant::Boolean(false),
        _ => {
            return DataValue {
                status: Some(StatusCode::BAD_ATTRIBUTE_ID_INVALID),
                ..DataValue::default()
            };
        }
    };
    DataValue {
        value: Some(val),
        status: Some(StatusCode::GOOD),
        ..DataValue::default()
    }
}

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
