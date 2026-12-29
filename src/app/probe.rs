//! Utilidad de diagnóstico `--probe` para verificar UUIDs BLE, características
//! Xiaomi MMA (`0xAF00` / `0xAF07` / `0xAF08`) y respuestas en vivo.

use crate::protocol::commands::{build_get_device_info, build_set_noise_mode, NoiseMode};

pub async fn run_probe(demo: bool) -> anyhow::Result<()> {
    println!("=== MiBuds Control · Modo Diagnóstico (--probe) ===");
    println!("Perfil objetivo : Redmi Buds 6 Pro");
    println!(
        "Trama GET_INFO  : {}",
        build_get_device_info(0x00).to_hex()
    );
    println!(
        "Trama SET_ANC   : {}",
        build_set_noise_mode(0x01, NoiseMode::Anc).to_hex()
    );
    println!(
        "Trama SET_TRANSP: {}",
        build_set_noise_mode(0x02, NoiseMode::Transparency).to_hex()
    );
    println!(
        "Trama SET_OFF   : {}",
        build_set_noise_mode(0x03, NoiseMode::Off).to_hex()
    );

    if demo {
        use crate::protocol::commands::parse_tlv_info;
        use crate::transport::mock::MockTransport;
        use crate::transport::{EarbudTransport, TransportEvent};

        println!("\nEjecutando prueba sobre transporte simulado (--demo)...");
        let mut t = MockTransport::new();
        let mut rx = t.subscribe();
        let name = t.connect().await?;
        println!("Conectado a: {name}");

        while let Ok(ev) = rx.try_recv() {
            if let TransportEvent::FrameReceived(f) = ev {
                println!("  RX {}: {:?}", f.to_hex(), parse_tlv_info(&f.payload));
            }
        }
        return Ok(());
    }

    #[cfg(any(target_os = "windows", feature = "ble"))]
    {
        use std::str::FromStr;
        use std::time::Duration;
        use btleplug::api::{Central, Manager as _, Peripheral as _, ScanFilter};
        use btleplug::platform::Manager;
        use uuid::Uuid;
        use crate::protocol::profile::{
            BLE_NOTIFY_CHAR_UUID, BLE_SERVICE_UUID, BLE_WRITE_CHAR_UUID, DeviceProfile,
        };

        let manager = Manager::new().await?;
        let adapters = manager.adapters().await?;
        let Some(adapter) = adapters.into_iter().next() else {
            anyhow::bail!("No se encontró ningún adaptador Bluetooth activo.");
        };

        println!("\nEscaneando dispositivos BLE durante 5 segundos...");
        adapter.start_scan(ScanFilter::default()).await?;
        tokio::time::sleep(Duration::from_secs(5)).await;
        let _ = adapter.stop_scan().await;

        let service_uuid = Uuid::from_str(BLE_SERVICE_UUID)?;
        let write_uuid = Uuid::from_str(BLE_WRITE_CHAR_UUID)?;
        let notify_uuid = Uuid::from_str(BLE_NOTIFY_CHAR_UUID)?;
        let profile = DeviceProfile::redmi_buds_6_pro();

        for p in adapter.peripherals().await? {
            let props = p.properties().await?.unwrap_or_default();
            let name = props.local_name.unwrap_or_else(|| "(sin nombre)".into());
            let has_af00 = props.services.contains(&service_uuid);
            if has_af00 || profile.matches_name(&name) {
                println!("\n-> Candidato encontrado: {name} [0xAF00={has_af00}]");
                if p.connect().await.is_ok() && p.discover_services().await.is_ok() {
                    let chars = p.characteristics();
                    let has_write = chars.iter().any(|c| c.uuid == write_uuid);
                    let has_notify = chars.iter().any(|c| c.uuid == notify_uuid);
                    println!("   Características: AF07(write)={has_write}, AF08(notify)={has_notify}");
                    let _ = p.disconnect().await;
                }
            }
        }
    }

    #[cfg(not(any(target_os = "windows", feature = "ble")))]
    {
        println!(
            "\nNota: En este entorno Linux el escaneo BLE está deshabilitado por defecto."
        );
        println!("Usa `--probe --demo` para validar las tramas o ejecuta en Windows 10/11.");
    }

    Ok(())
}
