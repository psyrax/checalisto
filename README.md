![Checalisto](docs/images/banner.png)

# Checalisto

Checador de entradas y salidas para un consultorio o negocio pequeño: una computadora compartida, un PIN por persona y
todos los registros guardados ahí mismo. Funciona en Windows, Mac y Linux.

**[Instrucciones y descargas](https://psyrax.github.io/checalisto/)** · [Todas las versiones](https://github.com/psyrax/checalisto/releases)

> **Versión de prueba, sin garantía y sin soporte.** Es software libre y se entrega tal cual. No se responden dudas ni
> se reciben reportes de errores. Mientras la pruebas, lleva otro registro de las horas.

| | |
|---|---|
| ![Checar](docs/images/marcar.png) | ![Reportes](docs/images/reportes.png) |

*Los nombres de las imágenes son inventados.*

## Qué hace

- **Checar:** eliges tu nombre, escribes tu PIN y marcas entrada, descanso o salida. Cada quien puede ver sus últimos 15 días.
- **Administrar:** empleados, horarios, correcciones con motivo, días libres y reportes en Excel o CSV.
- **Registros confiables:** las marcas no se borran. Una corrección anula la original, la enlaza y dice quién la hizo.
- **Preparado para fallas:** respaldo cada hora, recuperación si se dañan los datos y aviso si alguien le mueve al reloj.
- **Local:** sin cuentas ni telemetría. Solo usa internet para buscar actualizaciones, y solo si se lo pides.

## Límites

- La base de datos no está cifrada, y nadie puede distinguir si alguien prestó su PIN.
- Es para una sola computadora. No hace PDF ni calcula horas extra o nómina.
- Los instaladores no tienen firma digital de paga, así que Windows y Mac muestran una advertencia.
- No es asesoría legal. Consulta con tu contador o abogado qué tiene que registrar tu negocio.

## Actualizaciones

La página *Versión* busca en GitHub una versión nueva cuando se lo pides, o una vez al día si lo activas. Hace un respaldo,
descarga el paquete y revisa una firma Ed25519 que cubre la versión y el SHA-256 del archivo. Si no coincide, lo descarta y
la versión instalada sigue funcionando. La llave pública está en
[`crates/update/release-key.pub`](crates/update/release-key.pub).

## Compilar

El código y sus comentarios están en inglés.

```bash
cargo test --workspace      # reglas, fallas, 100 cierres a media escritura y actualizaciones contra un servidor local
CHECALISTO_DATA_DIR=/tmp/checalisto CHECALISTO_WINDOWED=1 cargo run -p checalisto

# Windows: se compila en un contenedor (Apple `container`) con MinGW y NSIS
container build -t checalisto-build -f installer/Containerfile installer    # solo la primera vez
./installer/build.sh

# Mac: en una Mac con las herramientas de Xcode
rustup target add aarch64-apple-darwin x86_64-apple-darwin                  # solo la primera vez
./installer/build-mac.sh

# Linux: en una máquina x86-64 con Docker
docker run --rm -v "$PWD:/src" -w /src rust:1-bullseye installer/build-linux.sh
```

| Carpeta | Qué tiene |
|---|---|
| `crates/core` | Reglas, base SQLite, respaldos y reportes, sin interfaz |
| `crates/update` | Buscar, descargar, verificar e instalar versiones; la herramienta `release-sign` |
| `crates/app` | Interfaz con Slint |
| `installer` | Empaquetado para cada sistema y arte |
| `docs` | Página de instrucciones; al imprimirla sale la hoja en PDF |

No modifiques un esquema de base de datos ya publicado: agrega al final de `MIGRATIONS` en `crates/core/src/store.rs`. Si
haces tu propia versión, cambia la llave pública y `RELEASES` en `crates/update/src/lib.rs`, o tus usuarios no podrán actualizar.

## Licencia

[GPL-3.0](LICENSE). Hecho con [Slint](https://slint.dev), usado aquí bajo la GPL. La fuente incluida es
[Source Sans 3](crates/app/assets/fonts/LICENSE-SourceSans3.txt) (OFL).
