# Hoja de Ruta — NeonPear Dock

Plan de desarrollo desde `v0.6.0` hacia `v1.4.0` y evolución multi-entorno, priorizando rendimiento nativo en Wayland y bajo consumo de recursos.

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
| **Resiliencia Wayland** | Supervivencia ante *hotplug* de monitores, recuperación al cierre de `layer_surface` sin matar el daemon y filtrado por superficie en `scale_factor`/`surface_enter` | Alta / Media | `v0.9` | ✅ Completado |
| **HiDPI / Escalado** | Escalado fraccionario nativo (`125%`, `150%`, `175%`) mediante `wp_fractional_scale_v1` y `wp_viewporter` con respaldo entero automático | Alta / Media | `v0.9` | ✅ Completado |
| **Memoria y GPU** | Caché GPU de íconos acotada (128 texturas), liberación inmediata de texturas de menú/fuentes y 0 *wakeups* de CPU en reposo (RAM/VRAM planas verificadas) | Alta / Baja | `v0.9` | ✅ Completado |
| **Configuración** | Esquema `config_version = 1` congelado, migración automática de `auto_hide`, saneamiento de rangos y pruebas unitarias de migración | Media / Baja | `v0.9` | ✅ Completado |
| **Empaquetado y CI** | Validación automática en CI (`appstreamcli validate`, `desktop-file-validate`) y pruebas de cobertura en los 9 idiomas de `dock-settings` | Media / Baja | `v0.9` | ✅ Completado |
| **Modularización** | Dividir los 4 archivos más extensos (`dock-wayland/src/lib.rs`, `dock-core/src/physics.rs`, `dock-render/src/stack.rs` y `dock-settings/src/main.rs`) en submódulos cohesivos sin cambiar comportamiento | Alta / Media | `v1.0` | ✅ Completado |
| **Auditoría de código** | Eliminar `unwrap()` y `expect()` evitables en todo el workspace, proteger restas de `Instant`, aplicar `clippy::pedantic` y blindar CI contra `warnings`, `unwrap_used` y `expect_used` | Alta / Baja | `v1.0` | ✅ Completado |
| **Dependencias y tests** | Limpiar crates o *features* innecesarias en `Cargo.toml` y ampliar pruebas unitarias en `dock-core` y `dock-wayland` (43 tests: migración, ordenación, i18n, matching, previews y DnD) | Media / Baja | `v1.0` | ✅ Completado |
| **Rendimiento GPU** | Adoptar `wgpu::MemoryHints::MemoryUsage` en `DeviceDescriptor` (GTT reducido de ~141 MB a ~21 MB) | Baja / Baja | `v1.0` | ✅ Completado |
| **Documentación** | Actualizar `README.md` con las novedades de `v0.6`–`v1.0` y preparar las notas finales de `v1.0.0` | Baja / Baja | `v1.0` | ✅ Completado |
| **GUI / Ajustes** | Refactorizar proporciones de ventana, distribución en columnas y contraste de encabezados en `dock-settings` para todos los esquemas de color de KDE Plasma | Alta / Baja | `v1.1` | ✅ Completado |
| **Íconos / Integración KDE** | Recarga en vivo de temas de íconos vía `inotify` y resolución mejorada de íconos temáticos para aplicaciones con identificadores o rutas no estándar (ej. Deezer) | Alta / Media | `v1.1` | ✅ Completado |
| **Tipografía** | Configuración independiente de tamaño, peso real (`fc-list`), cursiva y subrayado para etiquetas (*tooltips*) y *stacks* (abanico/cuadrícula/lista), preservando carga `mmap` | Alta / Media | `v1.1` | ✅ Completado |
| **Ventanas y Flujo** | Escala configurable de miniaturas de ventana (`100%`–`150%`) con captura proporcional en `KWin ScreenShot2` para conservar nitidez sin recortes | Media / Baja | `v1.1` | ✅ Completado |
| **KDE / Integración** | Barras de progreso minimalistas sobre íconos vía `com.canonical.Unity.LauncherEntry` (descargas, copias en Dolphin, compilaciones) | Alta / Media | `v1.2` | ✅ Completado |
| **Interacción** | Acción configurable para el clic central sobre aplicaciones (nueva instancia, cerrar ventana activa, minimizar todas, etc.) | Media / Baja | `v1.2` | ✅ Completado |
| **KDE / Wayland** | Filtrado opcional de aplicaciones/ventanas por Actividad de KDE Plasma actual (complemento al filtro por escritorio virtual) | Media / Media | `v1.3` | ✅ Completado |
| **GUI / Pulido visual** | Separador compacto: reducir el ancho de ranura del separador al 50 % del tamaño de un ícono | Media / Baja | `v1.4 (Fase 1)` | ✅ Completado |
| **Ventanas y Flujo** | Vistas previas de ventanas mejoradas: tamaño por defecto +20 % más grande (conservando margen para seguir aumentándolo desde ajustes) y marco con la misma transparencia/opacidad configurada para el dock | Alta / Baja | `v1.4 (Fase 1)` | ✅ Completado |
| **Empaquetado / KDE** | Empaquetado KDE Discover: asegurar que Discover lance `neonpear-dock` directamente (`NoDisplay=true` en `neonpear-dock-settings.desktop` + acción contextual `[Desktop Action settings]` en `neonpear-dock.desktop`) | Alta / Baja | `v1.4 (Fase 1)` | ✅ Completado |
| **Apariencia / KDE** | Tema adaptativo al fondo de pantalla: nuevo modo de color adaptativo en `dock-settings` (junto a Claro, Oscuro y Personalizado) que extrae el color dominante del fondo de pantalla actual de KDE Plasma y adopta automáticamente una variante clara u oscura según la polaridad del tema global de KDE (orientado a eventos, 0 % CPU en reposo) | Alta / Media | `v1.4 (Fase 2)` | ✅ Completado |
| **KDE / Multimedia** | Vista previa multimedia MPRIS2: tarjeta al pasar el cursor sobre reproductores de música anclados y en reproducción (Deezer, Spotify, YouTube Music, etc.) vía D-Bus MPRIS2, con portada cuadrada de esquinas redondeadas sobre fondo *blur / crystal clear*, metadatos, barra de progreso y controles de reproducción (0 % CPU en reposo) | Alta / Alta | `v1.4 (Fase 3)` | ✅ Completado |
| **Wayland / Interoperabilidad** | Compatibilidad con compositores `wlroots`/Hyprland (`ext-foreign-toplevel-list-v1` / `wlr-foreign-toplevel`) e interfaz D-Bus propia (`io.github.vicl89.NeonPearDock`) para control por teclado | Media / Alta | *Sin asignar* | 🗓️ Futuro |
| **Multi-entorno / Empaquetado** | Base compatible con GNOME y empaquetado nativo `.deb` para distros basadas en Debian/Ubuntu reutilizando `dock-core` y `dock-render` | Baja / Alta | *Sin asignar* | 🗓️ Futuro |

## Fuera de alcance (Descartado)

Para mantener el dock ligero, nativo y con bajo consumo de RAM, las siguientes funciones quedan descartadas:

- **Distribución en AppImage / Flatpak:** los paquetes nativos (RPM / COPR) garantizan integración directa con el entorno y evitan la sobrecarga de dependencias en contenedor.
- **Applets y widgets complejos dentro del dock** (reloj, clima, monitores de sistema).
- **Soporte para X11:** enfoque exclusivo *Wayland-first*.
- **Animaciones 3D o efectos pesados de partículas.**
- **Perfiles/presets de tema exportables** e **indicadores de app activa personalizables.**
