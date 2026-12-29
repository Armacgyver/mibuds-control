#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use clap::Parser;
use tokio::sync::mpsc;
use tracing_subscriber::EnvFilter;

use mibuds_control::app::config::AppConfig;
use mibuds_control::app::probe::run_probe;
use mibuds_control::app::state::{AppCommand, AppState, Controller};
use mibuds_control::app::tray::notify_text;
use mibuds_control::protocol::profile::DeviceProfile;
use mibuds_control::transport::mock::MockTransport;
use mibuds_control::transport::rfcomm::has_connected_target_device;
use mibuds_control::transport::EarbudTransport;

#[derive(Debug, Parser)]
#[command(
    name = "mibuds-control",
    about = "Control estilo Xiaomi Earbuds para Redmi Buds 6 Pro en Windows 10/11"
)]
struct Cli {
    /// Ejecuta con audífonos simulados (sin Bluetooth real).
    #[arg(long)]
    demo: bool,

    /// Ejecuta diagnóstico Bluetooth / tramas hexadecimales y sale.
    #[arg(long)]
    probe: bool,

    /// Inicia minimizado en la bandeja del sistema.
    #[arg(long)]
    minimized: bool,
}

fn build_transport(demo: bool) -> Box<dyn EarbudTransport> {
    if demo {
        return Box::new(MockTransport::new());
    }
    #[cfg(target_os = "windows")]
    {
        use mibuds_control::transport::rfcomm::RfcommTransport;
        Box::new(RfcommTransport::new(DeviceProfile::redmi_buds_6_pro()))
    }
    #[cfg(all(not(target_os = "windows"), feature = "ble"))]
    {
        use mibuds_control::transport::ble::BleTransport;
        Box::new(BleTransport::new(DeviceProfile::redmi_buds_6_pro()))
    }
    #[cfg(all(not(target_os = "windows"), not(feature = "ble")))]
    {
        tracing::warn!(
            "Transporte Bluetooth no habilitado en este entorno Linux; iniciando en modo simulación (--demo)."
        );
        Box::new(MockTransport::new())
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    unsafe {
        let _ = windows::Win32::System::Console::AttachConsole(
            windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive("info".parse()?))
        .init();

    let cli = Cli::parse();
    let rt = tokio::runtime::Runtime::new()?;

    if cli.probe {
        return rt.block_on(run_probe(cli.demo));
    }

    #[cfg_attr(not(feature = "gui"), allow(unused_variables))]
    let config = AppConfig::load();
    let low_battery_alerts = Arc::new(AtomicBool::new(config.low_battery_alerts));
    let user_disconnected = Arc::new(AtomicBool::new(false));
    let stale_disconnect_pending = Arc::new(AtomicBool::new(false));

    let state = Arc::new(Mutex::new(AppState {
        is_demo: cli.demo,
        ..AppState::default()
    }));
    let controller = Arc::new(Controller::new(state.clone()));
    #[cfg_attr(not(feature = "gui"), allow(unused_variables))]
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<AppCommand>();

    // Hilo de fondo para Bluetooth, watchdog de desconexión y auto-reconexión
    let ctrl_bg = controller.clone();
    let state_bg = state.clone();
    let state_verify = state.clone();
    let cmd_tx_ev = cmd_tx.clone();
    let cmd_tx_poll = cmd_tx.clone();
    let cmd_tx_verify = cmd_tx.clone();
    let user_disc_cmd = user_disconnected.clone();
    let user_disc_poll = user_disconnected.clone();
    let stale_flag_poll = stale_disconnect_pending.clone();
    let stale_flag_cmd = stale_disconnect_pending.clone();
    let alerts_ev = low_battery_alerts.clone();
    let demo_mode = cli.demo;

    rt.spawn(async move {
        let mut transport = build_transport(demo_mode);
        let mut events = transport.subscribe();

        let ctrl_ev = ctrl_bg.clone();
        tokio::spawn(async move {
            while let Ok(ev) = events.recv().await {
                let outcome = ctrl_ev.apply_incoming_event(ev);
                if outcome.noise_write_rejected {
                    let _ = cmd_tx_ev.send(AppCommand::RefreshNoise);
                } else if outcome.physical_state_changed {
                    let tx_refresh = cmd_tx_ev.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(600)).await;
                        let _ = tx_refresh.send(AppCommand::RefreshNoise);
                    });
                }
                if let Some(msg) = outcome.low_battery_alert {
                    if alerts_ev.load(Ordering::Relaxed) {
                        notify_text("Redmi Buds 6 Pro", &msg);
                    }
                }
            }
        });

        // Supervisión cada 5 s:
        // - Si conectado: refresco ligero cada 10 s y detección de enlace fantasma (> 30 s sin RX).
        // - Si desconectado (no manual): auto-reconexión en cuanto Windows detecte los audífonos.
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(5));
            let mut tick_count: u64 = 0;
            ticker.tick().await; // omitir disparo inmediato
            loop {
                ticker.tick().await;
                tick_count = tick_count.wrapping_add(1);

                let (connected, stale_link) = {
                    let st = state_bg.lock().unwrap();
                    let now = Instant::now();
                    let stale = if st.connected && !demo_mode {
                        match (st.last_rx_at, st.connected_at) {
                            (Some(last), _) => now.duration_since(last) > Duration::from_secs(30),
                            (None, Some(conn)) => now.duration_since(conn) > Duration::from_secs(30),
                            (None, None) => false,
                        }
                    } else {
                        false
                    };
                    (st.connected, stale)
                };

                if connected {
                    if stale_link {
                        tracing::warn!(
                            "Enlace RFCOMM sin respuesta por >30 s; cerrando sesión fantasma."
                        );
                        stale_flag_poll.store(true, Ordering::SeqCst);
                        user_disc_poll.store(false, Ordering::SeqCst);
                        let _ = cmd_tx_poll.send(AppCommand::Disconnect);
                    } else if tick_count % 2 == 0 {
                        let _ = cmd_tx_poll.send(AppCommand::RefreshInfo);
                    }
                } else if !user_disc_poll.load(Ordering::SeqCst) && !demo_mode {
                    let found = tokio::task::spawn_blocking(|| {
                        has_connected_target_device(&DeviceProfile::redmi_buds_6_pro())
                    })
                    .await
                    .unwrap_or(false);
                    if found {
                        let _ = cmd_tx_poll.send(AppCommand::Connect);
                    }
                }
            }
        });

        // Intento de conexión inicial automático
        ctrl_bg.execute(transport.as_mut(), AppCommand::Connect).await;

        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                AppCommand::Disconnect => {
                    let is_stale = stale_flag_cmd.swap(false, Ordering::SeqCst);
                    user_disc_cmd.store(!is_stale, Ordering::SeqCst);
                }
                AppCommand::Connect => {
                    stale_flag_cmd.store(false, Ordering::SeqCst);
                    user_disc_cmd.store(false, Ordering::SeqCst);
                }
                _ => {}
            }
            if let Some(epoch) = ctrl_bg.execute(transport.as_mut(), cmd).await {
                // Verificar el modo real sin bloquear el canal de comandos.
                let tx_v = cmd_tx_verify.clone();
                let st_v = state_verify.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(850)).await;
                    if st_v.lock().unwrap().is_pending_epoch(epoch) {
                        let _ = tx_v.send(AppCommand::VerifyNoise(epoch));
                    }
                    tokio::time::sleep(Duration::from_millis(1100)).await;
                    if st_v.lock().unwrap().is_pending_epoch(epoch) {
                        let _ = tx_v.send(AppCommand::VerifyNoise(epoch));
                    }
                });
            }
        }
    });

    #[cfg(feature = "gui")]
    {
        use eframe::egui::Vec2;
        use mibuds_control::app::ui::MiBudsApp;

        let viewport = eframe::egui::ViewportBuilder::default()
            .with_title("MiBuds Control · Redmi Buds 6 Pro")
            .with_icon(Arc::new(mibuds_control::app::icon::window_icon_data()))
            .with_inner_size(Vec2::new(370.0, 590.0))
            .with_min_inner_size(Vec2::new(340.0, 500.0))
            .with_resizable(true)
            .with_visible(!cli.minimized && !config.start_minimized);

        let options = eframe::NativeOptions {
            viewport,
            ..Default::default()
        };

        let alerts_ui = low_battery_alerts.clone();
        eframe::run_native(
            "MiBuds Control",
            options,
            Box::new(move |cc| {
                Ok(Box::new(MiBudsApp::new(
                    cc,
                    state,
                    config,
                    cmd_tx,
                    alerts_ui,
                )))
            }),
        )
        .map_err(|e| anyhow::anyhow!("Error en interfaz gráfica: {e}"))?;
    }

    #[cfg(not(feature = "gui"))]
    {
        println!("MiBuds Control iniciado sin GUI. Usa --probe --demo para verificar tramas.");
    }

    Ok(())
}
