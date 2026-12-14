use std::path::PathBuf;

use simulator_opcua_tps::model::Config;
use simulator_opcua_tps::state::Shared;
use simulator_opcua_tps::{server, sim, tps, web};

struct Args {
    data: PathBuf,
    http: String,
    opcua_port: Option<u16>,
    seed: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        data: PathBuf::from("simulator-opcua.json"),
        http: "0.0.0.0:8080".into(),
        opcua_port: std::env::var("OPCUA_PORT")
            .ok()
            .and_then(|v| v.parse().ok()),
        seed: None,
    };
    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data" => args.data = iter.next().ok_or("--data butuh path file")?.into(),
            "--http" => args.http = iter.next().ok_or("--http butuh host:port")?,
            "--seed" => args.seed = Some(iter.next().ok_or("--seed butuh path file")?.into()),
            "--opcua-port" => {
                let v = iter.next().ok_or("--opcua-port butuh nomor port")?;
                args.opcua_port = Some(v.parse().map_err(|_| format!("port tidak valid: {v}"))?);
            }
            "-h" | "--help" => {
                println!("simulator-opcua-tps [--data simulator-opcua.json] [--http 0.0.0.0:8080] [--opcua-port 4840] [--seed config.json]");
                std::process::exit(0);
            }
            other => return Err(format!("argumen tidak dikenal: {other}")),
        }
    }
    Ok(args)
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_target(false).init();

    let args = parse_args().unwrap_or_else(|err| {
        eprintln!("{err}");
        std::process::exit(2);
    });

    let loaded = match &args.seed {
        Some(seed) if !args.data.exists() && seed.exists() => Config::seed(seed),
        _ => Config::load(&args.data),
    };
    let mut config = loaded.unwrap_or_else(|err| {
        eprintln!("gagal membaca konfigurasi: {err}");
        std::process::exit(1);
    });
    if let Some(port) = args.opcua_port {
        config.settings.port = port;
    }

    let shared = Shared::new(config, args.data.clone(), args.opcua_port);
    shared.lock().persist();

    if let Err(err) = server::start(&shared).await {
        tracing::error!("{err}");
        let mut app = shared.lock();
        app.error = Some(err.clone());
        app.log(false, "error", err);
    }

    tokio::spawn(sim::run(shared.clone()));
    tokio::spawn(tps::start_sampler(shared.clone()));

    let listener = tokio::net::TcpListener::bind(&args.http)
        .await
        .unwrap_or_else(|err| {
            eprintln!("gagal membuka UI di {}: {err}", args.http);
            std::process::exit(1);
        });
    tracing::info!(
        "UI simulator OPC UA: http://{}  (data: {})",
        args.http,
        args.data.display()
    );
    if let Err(err) = axum::serve(listener, web::router(shared)).await {
        eprintln!("server UI berhenti: {err}");
    }
}
