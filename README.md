# MiBuds Control · Redmi Buds 6 Pro (Windows 10/11)

Aplicación de escritorio **ligera y minimalista** en **Rust** que replica el estilo de la app oficial **Xiaomi Earbuds** para controlar tus **Redmi Buds 6 Pro** desde PC.

Su característica principal es la **rotación instantánea** entre:

> **Cancelación de ruido (ANC) → Transparencia → Desactivado**

desde la bandeja del sistema (*system tray*), desde la ventana compacta o con un **atajo de teclado global** (`Ctrl+Alt+N` por defecto).

## Características principales
- **Rotación de modo en un clic / atajo global** (`Ctrl+Alt+N`, configurable + atajos individuales opcionales para cada modo).
- **Icono dinámico en la bandeja del sistema** (azul = ANC, verde = Transparencia, gris = Desactivado).
- **Interfaz compacta estilo Xiaomi Earbuds**:
  - Tarjetas de batería para auricular Izquierdo, Derecho y Estuche (con indicador ⚡ de carga).
  - Selector grande de 3 modos: **ANC | Off | Transparencia**.
  - Sub-controles contextuales: intensidad de ANC (*Adaptativo / Ligero / Equilibrado / Profundo*) y modo de transparencia (*Normal / Mejorar voces*).
  - Ajustes rápidos: detección de uso (in-ear), baja latencia (modo juego), conexión dual y ecualizador.
- **Modo simulación (`--demo`)**: prueba toda la app sin audífonos físicos.
- **Modo diagnóstico (`--probe`)**: inspecciona UUIDs BLE (`0xAF00` / `0xAF07` / `0xAF08`) y tramas hexadecimales con tus audífonos reales.

## Uso rápido en Windows 10/11

1. Empareja tus **Redmi Buds 6 Pro** en la configuración Bluetooth de Windows.
2. Ejecuta `mibuds-control.exe`.
3. Comandos útiles:
   - `mibuds-control.exe --demo` → Inicia en modo simulado.
   - `mibuds-control.exe --probe` → Escanea BLE y verifica el servicio Xiaomi MMA `0xAF00`.
   - `mibuds-control.exe --probe --demo` → Valida las tramas hexadecimales sin Bluetooth.
   - `mibuds-control.exe --minimized` → Arranca oculto en la bandeja del sistema.

## Compilar el `.exe`

### Opción A: En tu PC con Windows
```powershell
cargo test
cargo build --release
```
El ejecutable quedará en `target\release\mibuds-control.exe` (~6–10 MB).

### Opción B: Automáticamente con GitHub Actions
Sube este proyecto a GitHub y ejecuta el workflow **Build Windows Executable** en la pestaña **Actions**. Descargarás `mibuds-control.exe` listo para usar en el artefacto `mibuds-control-windows-x64`.

## Estructura del proyecto
- `src/protocol/`: tramas `FE DC BA ... EF`, `StreamDecoder`, autenticación SAFER+, comandos y perfil `Redmi Buds 6 Pro`.
- `src/transport/`: transporte BLE GATT (`btleplug`), respaldo RFCOMM (`0xFD2D`) y simulador `--demo`.
- `src/app/`: estado reactivo, `config.toml`, atajos globales, bandeja del sistema, `--probe` y UI minimalista (`egui`/`eframe`).
