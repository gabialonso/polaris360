<div align="center">

<img src="docs/readme/banner.webp" width="100%" alt="Polaris360">

<a href="README.md"><img src="docs/readme/lang-en.png" height="34" alt="English"></a> <a href="README.es.md"><img src="docs/readme/lang-es-on.png" height="34" alt="Español"></a>

### Pega un enlace. Ten un USB listo para tu Xbox 360.

Polaris360 descarga, extrae, convierte y copia tus propios juegos para una consola modificada con Aurora.<br>No hace falta que sepas de formatos, carpetas ni comandos.

<a href="https://github.com/gabialonso/polaris360/releases/latest/download/Polaris360-Setup.exe"><img src="docs/readme/download-windows-es.png" height="48" alt="Descargar para Windows"></a> &nbsp; <a href="https://github.com/gabialonso/polaris360/releases/latest/download/polaris360-x86_64.flatpak"><img src="docs/readme/download-linux-es.png" height="48" alt="Descargar para Linux"></a>

<sub>Gratis y de código abierto · Windows 10 o posterior, de 64 bits · Linux con Flatpak · <a href="CHANGELOG.md">Novedades (en inglés)</a></sub>

<br>

<img src="docs/screenshots/queue.jpg" width="100%" alt="La lista de descargas, con el progreso de cada juego">

</div>

## Cómo funciona

| | | |
|:-:|---|---|
| **1** | **Pega** | Un enlace de MediaFire, Pixeldrain, Internet Archive o directo. Si la descarga se corta, sigue desde ahí. |
| **2** | **Espera** | Extrae ZIP, 7z y RAR, también en partes o con contraseña, identifica el juego y convierte la ISO si hace falta. |
| **3** | **Copia** | Conecta un USB en FAT32, marca tus juegos y pulsa Copiar. Cada archivo va a su lugar y se vuelve a leer para comprobarlo. |
| **4** | **Juega** | Expulsa el USB desde la app y conéctalo a tu consola. |

<table>
<tr>
<td width="50%"><img src="docs/screenshots/usb.jpg" alt="Elegir el USB y los juegos"></td>
<td width="50%"><img src="docs/screenshots/guide.jpg" alt="La guía incluida"></td>
</tr>
<tr>
<td align="center">Mira qué cabe antes de copiar</td>
<td align="center">Una guía dentro de la app (F1)</td>
</tr>
</table>

<sub>Los juegos que se muestran son inventados.</sub>

## Tus archivos están a salvo

- **No borra ni reemplaza nada** en el USB.
- **Comprueba cada copia**: vuelve a leerla desde el USB. Si lo desconectas a mitad, conéctalo y copia de nuevo: lo que ya terminó se conserva.
- **Nunca ofrece el disco del sistema** como destino.
- **Rechaza los archivos sospechosos** que intentan escribir fuera de su carpeta.

> [!NOTE]
> Polaris360 es joven. La copia se prueba en cada cambio, pero no se han probado todos los juegos, carátulas ni consolas.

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

## Lo que no hace

No busca juegos, no los aloja ni recomienda sitios, y no se salta captchas, esperas ni cuentas de pago. Úsalo con juegos que sean tuyos.

## Gracias a

[AuroraAssetEditor](https://github.com/XboxUnity/AuroraAssetEditor) (formato de las carátulas) · [iso2god-rs](https://github.com/iliazeus/iso2god-rs) (conversión a GOD, [MIT](crates/xbox/LICENSE-iso2god)) · [aria2](https://aria2.github.io) (descargas) · [7-Zip](https://www.7-zip.org) (extracción) · [Selawik](https://github.com/microsoft/Selawik) (tipografía, OFL) · [Free60](https://free60.org) (documentación)

<div align="center">
<br>
<sub>Licencia <a href="LICENSE">GPL-3.0-only</a>. Sin relación con Microsoft ni respaldo suyo. Xbox y Xbox 360 son marcas de Microsoft.</sub>
</div>
