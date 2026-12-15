use std::sync::PoisonError;

use ua_wire::services::{attr, ReadValueId};
use ua_wire::{DataValue, DateTime, Identifier, LocalizedText, NodeId, QualifiedName, StatusCode, Variant};

use super::FOLDER_PREFIX;
use crate::model::{Access, Point};
use crate::state::Shared;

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
