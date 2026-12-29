//! Utilidad de diagnóstico `--probe` para verificar dispositivos Bluetooth Classic
//! conectados, canales SDP/RFCOMM (`0xFD2D`, XiaoAI, SPP) y respuestas en vivo.

use crate::protocol::commands::{
    build_get_device_info, build_get_noise_state, build_set_noise_mode, NoiseMode,
};

pub async fn run_probe(demo: bool) -> anyhow::Result<()> {
    println!("=== MiBuds Control v0.2.2 · Modo Diagnóstico (--probe) ===");
    println!("Perfil objetivo : Redmi Buds 6 Pro");
    println!(
        "Trama GET_INFO  : {}",
        build_get_device_info(0x00).to_hex()
    );
    println!(
        "Trama GET_NOISE : {}",
        build_get_noise_state(0x01).to_hex()
    );
    println!(
        "Trama SET_ANC   : {}",
        build_set_noise_mode(0x02, NoiseMode::Anc).to_hex()
    );
    println!(
        "Trama SET_TRANSP: {}",
        build_set_noise_mode(0x03, NoiseMode::Transparency).to_hex()
    );
    println!(
        "Trama SET_OFF   : {}",
        build_set_noise_mode(0x04, NoiseMode::Off).to_hex()
    );

    if demo {
        use crate::protocol::commands::{parse_config_snapshot, parse_device_info_tlv, opcode};
        use crate::transport::mock::MockTransport;
        use crate::transport::{EarbudTransport, TransportEvent};

        println!("\nEjecutando prueba sobre transporte simulado (--demo)...");
        let mut t = MockTransport::new();
        let mut rx = t.subscribe();
        let name = t.connect().await?;
        println!("Conectado a: {name}");
        let _ = t.send_frame(&build_get_device_info(0x10)).await;
        let _ = t.send_frame(&build_get_noise_state(0x11)).await;

        while let Ok(ev) = rx.try_recv() {
            if let TransportEvent::FrameReceived(f) = ev {
                if f.opcode == opcode::GET_CONFIG || f.opcode == opcode::NOTIFY_CONFIG {
                    println!(
                        "  RX op=0x{:02X} {} -> {:?}",
                        f.opcode,
                        f.to_hex(),
                        parse_config_snapshot(&f.payload)
                    );
                } else {
                    println!(
                        "  RX op=0x{:02X} {} -> {:?}",
                        f.opcode,
                        f.to_hex(),
                        parse_device_info_tlv(f.opcode, &f.payload)
                    );
                }
            }
        }
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        use std::time::Duration;
        use crate::protocol::commands::{
            build_get_wear_state, opcode, parse_config_snapshot, parse_device_info_tlv,
        };
        use crate::protocol::profile::{
            DeviceProfile, RFCOMM_SERVICE_UUID, STANDARD_SPP_UUID, XIAOAI_SPP_UUID,
        };
        use crate::transport::rfcomm::{
            list_connected_classic_devices, resolve_rfcomm_channels_verbose, RfcommTransport,
        };
        use crate::transport::{EarbudTransport, TransportEvent};

        let profile = DeviceProfile::redmi_buds_6_pro();
        println!("\n[1] Dispositivos Bluetooth Classic conectados en Windows:");
        let devices = list_connected_classic_devices()?;
        if devices.is_empty() {
            println!("    (ninguno reportado como conectado)");
        } else {
            for dev in &devices {
                let matched = profile.matches_name(&dev.name);
                println!(
                    "    - {} ({}) [coincide={}]",
                    dev.name, dev.mac_str, matched
                );
                if matched {
                    for (label, uuid) in [
                        ("MIUI   (0xFD2D)     ", RFCOMM_SERVICE_UUID),
                        ("XiaoAI (0x1101-8584)", XIAOAI_SPP_UUID),
                        ("SPP    (0x1101)     ", STANDARD_SPP_UUID),
                        ("Alt    (0xDF21FE2C) ", "df21fe2c-2515-4fdb-8886-f12c4d67927c"),
                        ("L2CAP  (0x0100)     ", "00000100-0000-1000-8000-00805f9b34fb"),
                    ] {
                        let (chs, detail) = resolve_rfcomm_channels_verbose(dev.mac_u64, uuid);
                        println!("      SDP {label}: {chs:?} ({detail})");
                    }
                }
            }
        }

        println!("\n[2] Probando conexión RFCOMM + autenticación SAFER+...");
        let mut transport = RfcommTransport::new(profile);
        let mut rx = transport.subscribe();
        match transport.connect().await {
            Ok(name) => {
                println!("    Conectado y autenticado con: {name}");
                let _ = transport.send_frame(&build_get_device_info(0x10)).await;
                tokio::time::sleep(Duration::from_millis(80)).await;
                let _ = transport.send_frame(&build_get_noise_state(0x11)).await;
                tokio::time::sleep(Duration::from_millis(80)).await;
                let _ = transport.send_frame(&build_get_wear_state(0x12)).await;

                let sleep = tokio::time::sleep(Duration::from_secs(3));
                tokio::pin!(sleep);
                loop {
                    tokio::select! {
                        _ = &mut sleep => break,
                        ev = rx.recv() => {
                            if let Ok(TransportEvent::FrameReceived(f)) = ev {
                                print!(
                                    "    RX type=0x{:02X} op=0x{:02X} st={:?} seq=0x{:02X} {}",
                                    f.frame_type.to_byte(),
                                    f.opcode,
                                    f.status,
                                    f.seq,
                                    f.to_hex()
                                );
                                if f.opcode == opcode::GET_DEVICE_INFO || f.opcode == opcode::REPORT_STATUS {
                                    print!(" -> {:?}", parse_device_info_tlv(f.opcode, &f.payload));
                                } else if f.opcode == opcode::GET_CONFIG || f.opcode == opcode::NOTIFY_CONFIG {
                                    print!(" -> {:?}", parse_config_snapshot(&f.payload));
                                }
                                println!();
                            }
                        }
                    }
                }
                let _ = transport.disconnect().await;
            }
            Err(e) => {
                println!("    No se pudo conectar por RFCOMM: {e}");
            }
        }
        println!("\n=== Fin del diagnóstico (pulsa Enter si CMD no muestra el prompt) ===");
    }

    #[cfg(not(target_os = "windows"))]
    {
        println!(
            "\nNota: En este entorno Linux el escaneo RFCOMM de Windows está deshabilitado."
        );
        println!("Usa `--probe --demo` para validar las tramas o ejecuta en Windows 10/11.");
    }

    Ok(())
}
