<div align="center">

<img src="docs/brand/icon.svg" width="96" alt="">

# Polaris360

Prepara tus propios juegos de Xbox 360 para una consola modificada con Aurora,<br>desde el enlace hasta el USB.

<a href="README.md"><img src="docs/readme/lang-en.png" height="34" alt="English"></a> <a href="README.es.md"><img src="docs/readme/lang-es-on.png" height="34" alt="Español"></a>

<a href="https://github.com/gabialonso/polaris360/releases/latest/download/Polaris360-Setup.exe"><img src="docs/readme/download-windows-es.png" height="48" alt="Descargar para Windows"></a> &nbsp; <a href="https://github.com/gabialonso/polaris360/releases/latest/download/polaris360-x86_64.flatpak"><img src="docs/readme/download-linux-es.png" height="48" alt="Descargar para Linux"></a>

<sub>Gratis y de código abierto · Windows 10 o posterior, de 64 bits · Linux con Flatpak · <a href="CHANGELOG.md">Novedades (en inglés)</a></sub>

<br>

<img src="docs/readme/steps-es.webp" width="100%" alt="1. Pega el enlace de tu juego. 2. Espera mientras descarga, extrae y convierte. 3. Copia el juego al USB. La app lo comprueba.">

<br><br>

<img src="docs/screenshots/queue.jpg" width="100%" alt="La lista de descargas, con el progreso de cada juego">

</div>

## Qué hace

- **Descarga** desde MediaFire, Pixeldrain, Internet Archive o un enlace directo, y sigue donde quedó si se corta.
- **Extrae** ZIP, 7z y RAR, también en partes o con contraseña.
- **Reconoce** el juego y lo convierte si hace falta.
- **Copia** cada archivo a su lugar en un USB en FAT32 y lo vuelve a leer para comprobarlo.

## Copiar al USB

<img src="docs/screenshots/usb.jpg" width="100%" alt="Elegir el USB y los juegos">

Marca tus juegos, mira si caben y pulsa Copiar. No se borra ni se reemplaza nada en el USB. Si lo sacas a mitad, conéctalo y copia de nuevo: los juegos que ya terminaron se conservan.

La app incluye una guía (F1), en español y en inglés.

## Instalar

**Windows.** Abre `Polaris360-Setup.exe`. Trae todo lo que necesita y no pide permisos de administrador. El instalador no está firmado, así que Windows puede mostrar un aviso: elige **Más información** y luego **Ejecutar de todas formas**.

**Linux.** Abre el `.flatpak` con tu centro de software, o ejecuta:

```sh
flatpak install --user ./polaris360-x86_64.flatpak
```

<details>
<summary>¿Dónde están mis descargas?</summary>

<br>

Puedes elegir la carpeta en Ajustes. Mientras tanto están aquí:

| | |
|---|---|
| Windows | `%LOCALAPPDATA%\polaris360\downloads` |
| Linux | `~/.var/app/io.github.gabialonso.polaris360/data/polaris360/downloads` |

En Windows se conservan al desinstalar. En Linux se borran si borras los datos de la app.

</details>

<details>
<summary>Pon un enlace «Abrir en Polaris360» en tu web</summary>

<br>

```html
<a href="polaris360:https://example.org/my-homebrew.7z">Abrir en Polaris360</a>
```

Polaris360 muestra el sitio y la dirección, y no descarga nada hasta que aceptas.

</details>

<details>
<summary>Compilarlo</summary>

<br>

En Linux necesitas UDisks, Rust 1.99 o posterior, `aria2c`, 7-Zip (`7zz` o `7z`) y, si tu 7-Zip no abre RAR, `unar`.

```sh
sudo dnf install rustup gcc aria2 7zip unar && rustup-init   # Fedora

cargo build --release
./target/release/polaris360       # la ventana
./target/release/polaris doctor   # la línea de comandos; comprueba lo que necesita
```

Los paquetes los crean [`packaging/io.github.gabialonso.polaris360.yml`](packaging/io.github.gabialonso.polaris360.yml) (Flatpak) y [`packaging/windows.ps1`](packaging/windows.ps1) (Windows). Para contribuir, a mano o con un agente de IA, empieza por [AGENTS.md](AGENTS.md).

</details>

> [!NOTE]
> Polaris360 es joven. La copia se prueba en cada cambio, pero no se han probado todos los juegos, carátulas ni consolas.

## Lo que no hace

No busca juegos, no los aloja ni recomienda sitios, y no se salta captchas, esperas ni cuentas de pago. Úsalo con juegos que sean tuyos.

## Gracias a

[AuroraAssetEditor](https://github.com/XboxUnity/AuroraAssetEditor) (formato de las carátulas) · [iso2god-rs](https://github.com/iliazeus/iso2god-rs) (conversión a GOD, [MIT](crates/xbox/LICENSE-iso2god)) · [aria2](https://aria2.github.io) (descargas) · [7-Zip](https://www.7-zip.org) (extracción) · [Selawik](https://github.com/microsoft/Selawik) (tipografía, OFL) · [Free60](https://free60.org) (documentación)

<div align="center">
<br>
<sub>Licencia <a href="LICENSE">GPL-3.0-only</a>. Sin relación con Microsoft ni respaldo suyo. Xbox y Xbox 360 son marcas de Microsoft.</sub>
</div>
