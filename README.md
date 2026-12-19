# NeonPear Dock

[![Release](https://img.shields.io/github/v/release/vicl89/neonpear-dock?include_prereleases&style=flat-square&color=89b4fa)](https://github.com/vicl89/neonpear-dock/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/vicl89/neonpear-dock/ci.yml?branch=master&style=flat-square&label=CI)](https://github.com/vicl89/neonpear-dock/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-a6e3a1?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-Wayland%20%2B%20wgpu-fab387?style=flat-square)](https://www.rust-lang.org/)
[![KDE Plasma 6](https://img.shields.io/badge/KDE%20Plasma-6%20(Wayland)-cba6f7?style=flat-square)](https://kde.org/plasma-desktop/)

**NeonPear Dock** (anteriormente *Glassdock*) es un dock nativo para **Wayland** y **KDE Plasma 6**, escrito en **Rust** y renderizado con **wgpu**, diseñado para ofrecer una experiencia fluida estilo macOS con efecto cristal (*glass blur*), magnificación suave, HiDPI fraccional y consumo mínimo de recursos.

---

## Vista previa

> **Video de demostración próximamente en YouTube.**
> *(Espacio reservado para incrustar la vista previa en video del dock en acción).*

---

## Características principales

### Apariencia, HiDPI y rendimiento
- **Renderizado acelerado por GPU (`wgpu`):** animaciones fluidas de magnificación, rebote (*bounce*) y transiciones de opacidad con `wgpu::MemoryHints::MemoryUsage`, caché de texturas acotada (128 íconos) y **0 *wakeups* de CPU en reposo**.
- **Escalado fraccional nativo (HiDPI):** integración con `wp_fractional_scale_v1` y `wp_viewporter` para renderizado nítido 1:1 en 125 %, 150 % y 175 % con respaldo entero automático.
- **Efecto cristal nativo y tinte personalizado:** integración con el desenfoque (*blur*) de KWin / `ext-background-effect` en Wayland, modo Claro/Oscuro automático y tinte personalizado tanto en el dock como en los *popovers* de carpetas.
- **Ícono oficial y lanzadores:** incluye `NeonPearDock.svg`, entrada de menú para el dock y lanzador independiente para la ventana de configuración (`neonpear-dock-settings`).

### Posicionamiento y multi-monitor
- **Soporte en las 4 posiciones de pantalla:** Abajo, Arriba, Izquierda y Derecha en Wayland.
- **Multi-monitor resiliente:** selector de monitor específico o modo **Seguir al cursor** con cambio en caliente y recuperación automática ante *hotplug* de pantallas o cierres de superficie.
- **Tooltips y menús contextuales en 4 direcciones:** flechas, animaciones elásticas y puente continuo de región de entrada (*input-region bridging*).
- **Auto-escalado proporcional y redimensionado estilo macOS:** reduce métricas en memoria cuando falta espacio lógico sin alterar `config.toml` y permite redimensionar en vivo arrastrando la barra separadora.

### Productividad e integración con KDE Plasma
- **Vistas previas de ventanas y *Aero Peek*:** miniaturas interactivas en vivo (`KWin ScreenShot2`) con botón de cierre y resaltado temporal a pantalla completa (`KWin HighlightWindow`).
- **Filtrado por escritorio virtual:** opción para mostrar únicamente aplicaciones/ventanas del escritorio virtual activo (`org_kde_plasma_virtual_desktop_management`).
- **Ocultado inteligente (*Auto-hide* / *Dodge windows*):** se oculta automáticamente ante ventanas y responde al borde del monitor.
- **Gestión de aplicaciones e interacción:** indicadores de estado, *badges* de notificaciones, rebote al lanzar, espaciadores, botón opcional tipo **Launchpad**, *drag & drop* de archivos sobre íconos y arrastre hacia afuera (*drag-out*) para desfijar.
- **Carpetas en pila (*Folder Stacks*):** vistas en **Abanico (Fan)**, **Cuadrícula (Grid)** y **Lista (List)** aceleradas por GPU con navegación en subcarpetas (botón **Atrás**), ordenación (nombre, fecha o tipo), navegación por teclado y carga asíncrona de miniaturas con caché Freedesktop.
- **Unidades USB dinámicas (`UDisks2`):** detección, apertura y expulsión de discos externos y memorias USB directamente en el dock.
- **Internacionalización (9 idiomas):** detección automática con respaldo tipográfico para CJK y cirílico.
- **Configuración en vivo y estabilidad:** cambios aplicados al instante desde `neonpear-dock-settings`, esquema `config_version = 1` con migración automática, bloqueo de instancia única y metadatos AppStream para KDE Discover.

---

## Evolución (desde Glassdock hasta v1.0)

- **Orígenes y transición (`v0.3` – `v0.4`):** workspace nativo en Rust (`wlr-layer-shell` + `wgpu`), soporte en 4 posiciones, auto-escalado proporcional, traducción a 9 idiomas, CI en GitHub Actions y empaquetado SRPM para Fedora COPR.
- **Folder Stacks y UDisks2 (`v0.5` – `v0.6`):** vistas Abanico, Cuadrícula y Lista aceleradas por GPU, navegación en subcarpetas, ordenación por carpeta, soporte multi-monitor y unidades USB dinámicas.
- **Ventanas, miniaturas y flujo KDE (`v0.7` – `v0.8`):** vistas previas en vivo (`ScreenShot2`), *Aero Peek* (`HighlightWindow`), redimensionado desde el separador, filtrado por escritorio virtual, navegación por teclado y miniaturas asíncronas en *Stacks*.
- **Estabilidad, HiDPI y arquitectura (`v0.9` – `v1.0`):** escalado fraccional nativo, supervivencia ante *hotplug*, esquema `config_version = 1`, `MemoryHints::MemoryUsage`, modularización completa del workspace, 43 pruebas unitarias y CI blindado contra `warnings` y `unwrap`/`expect`.

Para el detalle cronológico completo, consulta [CHANGELOG.md](CHANGELOG.md).

---

## Hoja de ruta

Todos los hitos planificados desde `v0.6.0` hasta **`v1.0.0`** están documentados y registrados en [ROADMAP.md](ROADMAP.md).

---

## Instalación en Fedora

[![Copr build status](https://copr.fedorainfracloud.org/coprs/vicl89/neonpear-dock/package/neonpear-dock/status_image/last_build.png)](https://copr.fedorainfracloud.org/coprs/vicl89/neonpear-dock/package/neonpear-dock/)

La forma recomendada es habilitar el repositorio **Fedora COPR**:

```bash
sudo dnf copr enable vicl89/neonpear-dock
sudo dnf install neonpear-dock
```

Para actualizar cuando salgan nuevas versiones:

```bash
sudo dnf upgrade neonpear-dock
```

También puedes descargar el paquete `.rpm` más reciente desde [Releases](https://github.com/vicl89/neonpear-dock/releases) e instalarlo manualmente:

```bash
sudo dnf install -y ./neonpear-dock-*.rpm
```

El paquete configura automáticamente el inicio con la sesión (`/etc/xdg/autostart/neonpear-dock.desktop`) y agrega los lanzadores al menú de aplicaciones.

### Compilar desde el código fuente

```bash
git clone https://github.com/vicl89/neonpear-dock.git
cd neonpear-dock
cargo build --release --workspace
```

Los binarios quedarán en `target/release/neonpear-dock` y `target/release/neonpear-dock-settings`.

---

## Autor y soporte

Desarrollado por **FVidriales** (`fernando.vidriales.89@gmail.com`).

Si el proyecto te resulta útil, puedes apoyar su desarrollo aquí:
<a href="https://paypal.me/fvidriales"><img src="https://img.shields.io/badge/Donar-PayPal-00457C?style=flat-square&logo=paypal&logoColor=white" alt="Donar con PayPal"></a>
