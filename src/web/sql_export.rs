use std::fmt::Write;
use std::sync::PoisonError;

use crate::state::App;

#[must_use]
pub fn generate_fep_sql(app: &App, id_rtu: i64, host: &str) -> String {
    let port = app
        .primary
        .as_ref()
        .map_or(app.config.settings.port, |p| p.bound_port);
    let url = format!("opc.tcp://{host}:{port}");
    let rtu_uuid = format!("51a00000-0000-4000-8000-{id_rtu:012x}");

    let mut sql = String::new();
    let _ = writeln!(sql, "-- Seed PostgreSQL untuk FEP OPC UA");
    let _ = writeln!(sql, "-- Endpoint: {url} | id_rtu: {id_rtu}");
    let _ = writeln!(sql, "BEGIN;");
    let _ = writeln!(
        sql,
        "INSERT INTO opc_uas (id, id_rtu, state_rtu, pair, ip_address, is_deleted)\n\
         VALUES ('{rtu_uuid}'::uuid, {id_rtu}, true, 0, '{}', false)\n\
         ON CONFLICT (id) DO UPDATE SET ip_address = EXCLUDED.ip_address, state_rtu = true, is_deleted = false;",
        esc(&url)
    );

    let mut idx = 1usize;
    for p in &app.config.points {
        let Some(ioa) = p.data.ioa else { continue };
        let node_uuid = format!("51a00001-0000-4000-8000-{idx:012x}");
        let dp_uuid = format!("51a00002-0000-4000-8000-{idx:012x}");
        let addr = format!("ns={};i={ioa}", p.data.namespace);
        let _ = writeln!(
            sql,
            "INSERT INTO data_object_client_opc_uas (id, id_opcua_client, address, is_deleted)\n\
             VALUES ('{node_uuid}'::uuid, '{rtu_uuid}'::uuid, '{}', false)\n\
             ON CONFLICT (id) DO UPDATE SET address = EXCLUDED.address, is_deleted = false;",
            esc(&addr)
        );
        let _ = writeln!(
            sql,
            "INSERT INTO master_datapoints (id, id_rtu, ioa, tag, protocol, is_deleted)\n\
             VALUES ('{dp_uuid}'::uuid, {id_rtu}, {ioa}, '{}', 'OPCUA', false)\n\
             ON CONFLICT (id) DO UPDATE SET tag = EXCLUDED.tag, ioa = EXCLUDED.ioa, is_deleted = false;",
            esc(&p.data.tag)
        );
        idx += 1;
    }

    let slab = app.bulk.read().unwrap_or_else(PoisonError::into_inner);
    for i in 0..slab.values.len() {
        let ioa = slab.ioa_base + i as u32;
        let node_uuid = format!("51a00001-0000-4000-8000-{idx:012x}");
        let dp_uuid = format!("51a00002-0000-4000-8000-{idx:012x}");
        let addr = format!("ns=2;i={ioa}");
        let tag = format!("TPS_{}", i + 1);
        let _ = writeln!(
            sql,
            "INSERT INTO data_object_client_opc_uas (id, id_opcua_client, address, is_deleted)\n\
             VALUES ('{node_uuid}'::uuid, '{rtu_uuid}'::uuid, '{addr}', false)\n\
             ON CONFLICT (id) DO UPDATE SET address = EXCLUDED.address, is_deleted = false;"
        );
        let _ = writeln!(
            sql,
            "INSERT INTO master_datapoints (id, id_rtu, ioa, tag, protocol, is_deleted)\n\
             VALUES ('{dp_uuid}'::uuid, {id_rtu}, {ioa}, '{tag}', 'OPCUA', false)\n\
             ON CONFLICT (id) DO UPDATE SET tag = EXCLUDED.tag, ioa = EXCLUDED.ioa, is_deleted = false;"
        );
        idx += 1;
    }

    let _ = writeln!(sql, "COMMIT;");
    sql
}

fn esc(s: &str) -> String {
    s.replace('\'', "''")
}
