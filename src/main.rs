// SPDX-License-Identifier: MIT-0

mod didl;
mod http;
mod ssdp;
mod util;

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;

use clap::{ArgAction, Parser};

pub struct Config {
    /// Canonical path of the directory being served.
    pub root: PathBuf,
    /// Friendly name advertised over SSDP.
    pub name: String,
    pub uuid: String,
    pub port: u16,
    pub host: String,
    pub bind: IpAddr,
    /// IPv4 address of the interface SSDP should use for multicast.
    pub iface: Option<Ipv4Addr>,
    /// Append a "(+N subs)" hint to titles that have sidecar subtitles.
    pub subs_count: bool,
}

impl Config {
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    pub fn location(&self) -> String {
        format!("{}/rootDesc.xml", self.base_url())
    }
}

pub type Shared = Arc<Config>;

#[derive(Parser, Debug)]
#[command(
    name = "dlnaserv",
    version,
    about = "Serve a directory over DLNA/UPnP to local video players",
    long_about = None
)]
struct Args {
    /// Directory to share
    dir: PathBuf,

    /// Friendly name shown in DLNA clients
    #[arg(short, long, default_value = "dlnaserv")]
    name: String,

    /// HTTP port for descriptions and media
    #[arg(short, long, default_value_t = 8200)]
    port: u16,

    /// Address to bind the HTTP server to
    #[arg(long, default_value = "0.0.0.0")]
    bind: IpAddr,

    /// Host/IP advertised to clients (defaults to the LAN address)
    #[arg(long)]
    host: Option<String>,

    /// Append "(+N subs)" to titles that have sidecar subtitles
    #[arg(
        long,
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        action = ArgAction::Set
    )]
    subs_count: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();

    let root = args
        .dir
        .canonicalize()
        .map_err(|err| format!("cannot open directory {:?}: {err}", args.dir))?;
    if !root.is_dir() {
        return Err(format!("{:?} is not a directory", args.dir).into());
    }

    let local_ip = util::local_ip();
    let iface = match local_ip {
        Some(IpAddr::V4(ip)) if !ip.is_loopback() => Some(ip),
        _ => None,
    };
    let host = args.host.unwrap_or_else(|| {
        local_ip
            .map(|ip| ip.to_string())
            .unwrap_or_else(|| "127.0.0.1".to_string())
    });
    let uuid = util::make_uuid(&format!("{}:{}", args.name, root.to_string_lossy()));

    let config = Arc::new(Config {
        root: root.clone(),
        name: args.name,
        uuid,
        port: args.port,
        host,
        bind: args.bind,
        iface,
        subs_count: args.subs_count,
    });

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let app = http::router(config.clone());
        let listener = tokio::net::TcpListener::bind((config.bind, config.port))
            .await
            .map_err(|err| format!("cannot listen on {}:{}: {err}", config.bind, config.port))?;

        println!("dlnaserv {}", env!("CARGO_PKG_VERSION"));
        println!("Sharing: {}", root.display());
        println!("Name:    {}", config.name);
        println!("UDN:     uuid:{}", config.uuid);
        println!("HTTP:    {}", config.base_url());
        println!("SSDP:    announcing on 239.255.255.250:1900");
        println!("Press Ctrl+C to stop.");

        tokio::spawn(ssdp::run(config.clone()));

        tokio::select! {
            result = axum::serve(listener, app) => {
                if let Err(err) = result {
                    eprintln!("http: {err}");
                }
            }
            _ = tokio::signal::ctrl_c() => {
                println!("Shutting down...");
                ssdp::send_byebye(&config);
            }
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;

    Ok(())
}
