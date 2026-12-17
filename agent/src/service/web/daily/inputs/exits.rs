//! Each VPN exit's address and forwarded port, as its control server tells
//! them (`network/data/outbound.ts`: `loadTunnel`), read by the services
//! reader on the exit's control link. The exits it may read are named by
//! `DAEDALUS_SERVICES_EXITS`, in the same order as the reader's list, and a
//! tunnel is joined to its exit by container name.
use super::{services::read, Path, Result, Value};
use anyhow::Context;
use daedalus_queries::services::{exits as named, Read};
use serde_json::json;

pub(super) async fn exits(data: &mut Value, socket: &Path) -> Result<()> {
    let names = named(&std::env::var("DAEDALUS_SERVICES_EXITS").unwrap_or_default())
        .context("invalid DAEDALUS_SERVICES_EXITS")?;
    let Some(tunnels) = data.get_mut("tunnels").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for tunnel in tunnels {
        let place = tunnel["container"]
            .as_str()
            .and_then(|c| names.iter().position(|n| n == c))
            .and_then(|n| u8::try_from(n).ok());
        let (ip, port) = match place {
            Some(n) => {
                let ip = read(socket, Read::PublicIp(n)).await?;
                let port = if tunnel["portForwarding"] == true {
                    read(socket, Read::PortForward(n)).await?
                } else {
                    Value::Null
                };
                (ip, port)
            }
            None => (Value::Null, Value::Null),
        };
        set(tunnel, &ip, &port);
    }
    Ok(())
}

/// The tunnel's `exit` and `port`, as `loadTunnel` writes them.
fn set(tunnel: &mut Value, ip: &Value, port: &Value) {
    let field = |key: &str| ip.get(key).cloned().unwrap_or(Value::Null);
    tunnel["exit"] = json!({
        "ip": field("public_ip"),
        "country": field("country"),
        "city": field("city"),
        "region": field("region"),
        "org": field("organization"),
        "timezone": field("timezone"),
    });
    // A forwarded port of 0 is gluetun for "none yet".
    tunnel["port"] = match port.get("port").and_then(Value::as_f64) {
        Some(p) if p > 0.0 => port["port"].clone(),
        _ => Value::Null,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tunnel_takes_its_exit_and_a_real_port() {
        let mut tunnel =
            json!({"container": "gluetun", "portForwarding": true, "exit": {}, "port": 7});
        set(
            &mut tunnel,
            &json!({"public_ip": "203.0.113.9", "country": "Netherlands", "organization": "AS9009 M247"}),
            &json!({"port": 51413}),
        );
        assert_eq!(
            tunnel["exit"],
            json!({"ip": "203.0.113.9", "country": "Netherlands", "city": null, "region": null,
                   "org": "AS9009 M247", "timezone": null})
        );
        assert_eq!(tunnel["port"], json!(51413));
        set(&mut tunnel, &Value::Null, &json!({"port": 0}));
        assert_eq!(tunnel["exit"]["ip"], Value::Null);
        assert_eq!(tunnel["port"], Value::Null);
    }
}
