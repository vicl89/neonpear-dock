# Hoja de Ruta — NeonPear Dock

Plan de desarrollo desde `v0.6.0` hacia `v1.0.0`, priorizando rendimiento nativo en Wayland y bajo consumo de recursos.

## Próximas funciones

| Categoría | Función | Prioridad / Complejidad | Versión objetivo | Estado |
| :--- | :--- | :--- | :--- | :--- |
| **Rendimiento** | Cargar únicamente la tipografía activa del sistema al arranque (evitar escaneo completo de fuentes) y evaluar recarga dinámica al cambiar la fuente del sistema | Alta / Media | `v0.6` | ✅ Completado |
| **GUI / Ajustes** | Adoptar el tamaño de fuente por defecto del sistema en la ventana de ajustes y rediseñar su disposición para aprovechar mejor el espacio horizontal | Alta / Baja | `v0.6` | ✅ Completado |
| **GUI / Stacks** | Ícono SVG dedicado para la flecha en modos Abanico y Cuadrícula (variante clara/oscura y selección adaptativa por luminancia en modo personalizado) | Media / Baja | `v0.6` | ✅ Completado |
| **Interacción** | Quitar accesos fijados arrastrándolos fuera del dock (*drag & drop* hacia afuera) con animación fluida de presencia y reordenado | Alta / Baja | `v0.6` | ✅ Completado |
| **Carpetas / Stacks** | Navegación dentro de subcarpetas (clic en `▸` en modo Lista/Grid) + botón "Atrás" | Alta / Media | `v0.6` | ✅ Completado |
| **Carpetas / Stacks** | Ordenar contenido (por nombre, fecha de modificación o tipo) desde clic derecho | Media / Baja | `v0.6` | ✅ Completado |
| **Multi-monitor** | Selector de monitor específico o modo "seguir al cursor" en configuraciones multi-pantalla | Alta / Media | `v0.6` | ✅ Completado |
| **Ventanas y Flujo** | Vista previa de ventanas al pasar el cursor con miniaturas reales (`KWin ScreenShot2`), tarjetas interactivas, botón cerrar e interruptor en ajustes | Alta / Alta | `v0.7` | ✅ Completado |
| **Ventanas y Flujo** | Efecto *Aero Peek* al pasar el cursor sobre una miniatura (resaltado temporal de ventana vía `KWin HighlightWindow` manteniendo el dock visible) | Media / Media | `v0.7` | ✅ Completado |
| **Interacción (macOS)** | Redimensionar el dock arrastrando la barra separadora (con cursor de redimensionado) | Media / Baja | `v0.7` | ✅ Completado |
| **Multi-monitor (Fix)** | Corregir el modo "Seguir al cursor" en KDE Plasma 6 / Wayland | Alta / Media | `v0.7` | ✅ Completado |
| **Rendimiento / Stacks** | Optimizar la carga de Stacks en carpetas con imágenes pesadas (caché Freedesktop `~/.cache/thumbnails/` y decodificación asíncrona progresiva sin bloquear la UI) | Alta / Media | `v0.8` | ✅ Completado |
| **Ventanas y Flujo** | Interruptor independiente para el efecto *Aero Peek* (`HighlightWindow`) en `dock-settings` (traducido a los 9 idiomas) | Media / Baja | `v0.8` | ✅ Completado |
| **KDE / Wayland** | Filtrado opcional de aplicaciones/ventanas por escritorio virtual actual (`org_kde_plasma_window_management`) | Media / Media | `v0.8` | ✅ Completado |
| **Carpetas / Stacks** | Navegación por teclado con flechas y `Enter` en modos Cuadrícula y Lista (paridad con macOS) | Baja / Baja | `v0.8` | ✅ Completado |
| **Resiliencia Wayland** | Manejo robusto de suspensión/reanudación, reconexión tras reinicio de `kwin_wayland` y conexión/desconexión en caliente de monitores sin superficies huérfanas | Alta / Media | `v0.9` | ⏳ Pendiente |
| **HiDPI / Escalado** | Auditoría y ajuste de nitidez (iconos, texto, bordes y *popovers*) con escalado fraccionario (`125%`, `150%`, `175%`) y configuraciones multi-monitor con escalas mixtas | Alta / Media | `v0.9` | ⏳ Pendiente |
| **Memoria y GPU** | Perfilado de sesiones largas (ciclos de Stacks, vistas previas, cambios de tema y monitor) para garantizar RAM plana y cero fugas de texturas `wgpu` | Alta / Baja | `v0.9` | ⏳ Pendiente |
| **Configuración** | Congelar el esquema de `config.toml` para `v1.0.0`, limpiar campos heredados manteniendo retrocompatibilidad y sumar pruebas automatizadas de migración | Media / Baja | `v0.9` | ⏳ Pendiente |
| **Empaquetado y CI** | Validación automática en CI (`appstreamcli validate` y `desktop-file-validate`), revisión de los 9 idiomas en `dock-settings` y actualización de capturas/GIFs en `README.md` | Media / Baja | `v0.9` | ⏳ Pendiente |
| **Modularización** | Dividir los 4 archivos más extensos (`dock-wayland/src/lib.rs`, `dock-core/src/physics.rs`, `dock-render/src/stack.rs` y `dock-settings/src/main.rs`) en submódulos cohesivos sin cambiar comportamiento | Alta / Media | `v1.0` | ⏳ Pendiente |
| **Auditoría de código** | Eliminar `unwrap()` y `expect()` evitables en rutas críticas (IPC, D-Bus, Wayland, `.desktop`) y aplicar revisión selectiva con `clippy::pedantic` | Alta / Baja | `v1.0` | ⏳ Pendiente |
| **Dependencias y tests** | Limpiar crates o *features* innecesarias en `Cargo.toml` y ampliar pruebas unitarias en `dock-core` (migración de `config.toml`, ordenación e i18n) | Media / Baja | `v1.0` | ⏳ Pendiente |

## Fuera de alcance (Descartado)

Para mantener el dock ligero, nativo y con bajo consumo de RAM, las siguientes funciones quedan descartadas:

- **Distribución en AppImage / Flatpak:** los paquetes nativos (RPM / COPR) garantizan integración directa con el entorno y evitan la sobrecarga de dependencias en contenedor.
- **Applets y widgets complejos dentro del dock** (reloj, clima, monitores de sistema).
- **Soporte para X11:** enfoque exclusivo *Wayland-first*.
- **Animaciones 3D o efectos pesados de partículas.**
- **Perfiles/presets de tema exportables** e **indicadores de app activa personalizables.**
