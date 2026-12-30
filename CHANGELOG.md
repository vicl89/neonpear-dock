# Changelog

Historial de cambios y evolución de **NeonPear Dock** (anteriormente *Glassdock*).

## [1.4.0] - 2026-12-30
### Añadido
- **Tema de cristal adaptativo al fondo de pantalla (Fase 2)**: nuevo modo de apariencia *Adaptativo* en `neonpear-dock-settings` (traducido a los 9 idiomas) que extrae de forma efímera y orientada a eventos el color dominante del fondo de pantalla actual de KDE Plasma y ajusta automáticamente la variante clara u oscura según la polaridad del tema global de KDE (0 % CPU en reposo).
- **Vista previa multimedia MPRIS2 (Fase 3)**: tarjeta interactiva al pasar el cursor sobre reproductores de música anclados y activos (Deezer, Spotify, YouTube Music, etc.) vía D-Bus MPRIS2, con portada cuadrada de esquinas redondeadas sobre fondo cristal con *blur*, metadatos de pista, barra de progreso y controles de reproducción (0 % CPU en reposo), junto con su interruptor en `neonpear-dock-settings` en los 9 idiomas.

### Mejorado
- **Pulido visual y vistas previas de ventanas (Fase 1)**: ranura del separador reducida al 50 % del tamaño de ícono y vistas previas de ventanas un 20 % más grandes por defecto con marco cristal unificado que adopta la misma opacidad y *blur* configurados para el dock.
- **Integración con KDE Discover (Fase 1)**: `NoDisplay=true` en `neonpear-dock-settings.desktop` y acción contextual `[Desktop Action settings]` en `neonpear-dock.desktop` para que Discover lance directamente `neonpear-dock`.

## [1.3.0] - 2026-12-29
### Añadido
- **Filtrado opcional de ventanas por Actividad de KDE Plasma**: nuevo monitor orientado a eventos vía D-Bus (`org.kde.ActivityManager.Activities`, 0 % CPU en reposo) integrado con los eventos de actividad de `org_kde_plasma_window` en Wayland para filtrar aplicaciones y ventanas a la Actividad actual (complemento del filtro por escritorio virtual), con interruptor en `neonpear-dock-settings` traducido a los 9 idiomas.

## [1.2.0] - 2026-12-29
### Añadido
- **Barras de progreso sobre íconos (`com.canonical.Unity.LauncherEntry`)**: renderizado minimalista acelerado por GPU (`progress.wgsl`) sobre el ícono de aplicaciones que reportan progreso por D-Bus (descargas, copias de archivos en Dolphin, compilaciones, etc.), con animación suave y adaptación al tema claro u oscuro.
- **Acción configurable para el clic central sobre aplicaciones**: nuevo selector en *Comportamiento → Interacción* (traducido a los 9 idiomas) para elegir entre abrir una **nueva instancia** (por defecto), **cerrar la ventana activa**, **minimizar todas las ventanas** de la aplicación o **no realizar acción**.

## [1.1.1] - 2026-12-22
### Corregido
- **Pico de ~99 % de CPU ante ráfagas de eventos de KWin (p. ej. al abrir la configuración de Klassy)**: añadida una caché en memoria dentro de `AppCatalog` para rutas de íconos resueltas (incluyendo fallos `None`), evitando búsquedas repetitivas en disco (`statx`) en cada `sync_dock_state()` y limpiándola únicamente al recibir `IconThemeChanged`.

## [1.1.0] - 2026-12-22
### Añadido
- **Tipografía independiente para etiquetas y *stacks***: controles dedicados en *Apariencia* para ajustar tamaño (`px`), peso real disponible en el sistema (detectado dinámicamente con `fc-list`), cursiva y subrayado por separado en *tooltips* y vistas de carpeta (abanico, cuadrícula y lista), manteniendo la carga de fuentes mediante `mmap`.
- **Escala de miniaturas de ventana (`100%`–`150%`)**: nuevo deslizador en *Comportamiento* que escala las tarjetas de vista previa y solicita una resolución proporcional a `KWin ScreenShot2` para evitar desenfoque y recortes.
- **Recarga en vivo de temas de íconos**: vigilancia de `kdeglobals` mediante `inotify` para aplicar cambios de tema de íconos en caliente sin reiniciar el dock.

### Mejorado
- **Interfaz de `dock-settings`**: nuevas proporciones de ventana, tarjetas en dos columnas y contraste de encabezados optimizado para esquemas claros, oscuros y personalizados de KDE Plasma.
- **Resolución de íconos temáticos**: mejor emparejamiento de íconos del tema activo para aplicaciones con rutas absolutas o identificadores no estándar (como Deezer).
- **Cobertura de pruebas**: ampliada a 44 pruebas unitarias en el workspace incluyendo escalado de `PreviewLayout` e integridad de traducciones en los 9 idiomas.

## [1.0.1] - 2026-12-19

### Performance
- Initialize `wgpu` with Vulkan first and fall back to GL only if needed (honoring `WGPU_BACKEND` when set), avoiding unnecessary `libgallium` loading (~22 MB RSS saved).
- Load system fonts via `fontdb::Source::File` (shared `mmap`) and probe only the first 8 KB of SFNT headers in `is_variable_font` instead of reading full font binaries into the heap, cutting idle `Private_Dirty` memory from ~42 MB to ~9.3 MB and total RSS from ~105 MB to ~57 MB.

## [1.0.0] - 2026-12-19
### Arquitectura y mantenimiento
- **Modularización completa del workspace**: división de los cuatro archivos más extensos en submódulos cohesivos sin cambios de comportamiento:
  - `dock-wayland`: extracción de `dnd`, `keyboard`, `menu_actions`, `pointer`, `surface` y `render` (`lib.rs` reducido de 4,104 a 948 líneas).
  - `dock-core`: división de `physics.rs` en `physics/{mod,types,menu,layout,tests}.rs`.
  - `dock-render`: división de `stack.rs` en `stack/{mod,modes,paint}.rs`.
  - `dock-settings`: división de `main.rs` en `system`, `theme`, `widgets` y `tabs`.

### Rendimiento y calidad
- **Menor huella de memoria GPU**: adopción de `wgpu::MemoryHints::MemoryUsage` en `DeviceDescriptor` (GTT reducido de ~141 MB a ~21 MB).
- **Auditoría de robustez y CI estricto**: eliminación de `unwrap()`/`expect()` evitables en targets de producción, protección de restas de `Instant`, limpieza selectiva de `clippy::pedantic` y blindaje en GitHub Actions con `-D warnings -D clippy::unwrap_used -D clippy::expect_used`.
- **Dependencias y cobertura de pruebas**: poda de *features* sin uso en `resvg`, `tokio`, `futures-util` y `eframe`, y ampliación de la suite a **43 pruebas unitarias** (migración de `config.toml`, ordenación/paginación de stacks, i18n, *matching* de apps, *hit-testing* de vistas previas y parseo de URIs DnD).

## [0.9.0] - 2026-12-14
### Añadido
- **Soporte HiDPI fraccional nativo**: integración de `wp_fractional_scale_v1` y `wp_viewporter` para renderizado 1:1 en factores como 125 %, 150 % y 175 % sin reescalado borroso, con respaldo automático a escala entera.
- **Esquema de configuración congelado (`config_version = 1`)**: migración automática de opciones heredadas (`auto_hide`), saneamiento de rangos en caliente y suite de pruebas de migración.
- Validación automatizada en CI de archivos AppStream/desktop y cobertura de traducciones en los 9 idiomas soportados.

### Corregido y mejorado
- **Resiliencia Wayland y multi-monitor**: el daemon sobrevive al *hotplug* de monitores y cierres de superficie del compositor migrando automáticamente a otra salida disponible o esperando reconexión, filtrando eventos `scale_factor` y `surface_enter` por superficie.
- **Optimización de memoria y GPU**: límite con poda en `texture_cache` (128 texturas), liberación inmediata de la textura del menú contextual al cerrarse, limpieza completa de cachés de glifos al cambiar la tipografía del sistema y cero *wakeups* de CPU en reposo.

## [0.8.0] - 2026-12-14
### Añadido
- Filtrado opcional de ventanas por escritorio virtual mediante `org_kde_plasma_virtual_desktop_management`.
- Navegación por teclado (flechas, Enter, Backspace, Escape) en carpetas fijadas (*Stacks*) en modo Cuadrícula y Lista.
- Carga asíncrona de miniaturas en segundo plano para carpetas fijadas.

### Corregido y mejorado
- Pulido visual en *Stacks*: antialiasing en etiquetas y miniaturas de Abanico (*Fan*), esquinas redondeadas y sombras sutiles.

## [0.7.0] - 2026-12-09
### Añadido
- **Vista previa de ventanas al pasar el cursor**: tarjetas interactivas con miniaturas en tiempo real vía `org.kde.KWin.ScreenShot2` (autorizado mediante `X-KDE-DBUS-Restricted-Interfaces` en el archivo `.desktop`), indicador de estado, clic para enfocar/restaurar y botón de cierre (`×`).
- **Efecto *Aero Peek* nativo**: al posar el cursor sobre una miniatura, KWin resalta temporalmente la ventana a tamaño completo mediante `org.kde.KWin.HighlightWindow` manteniendo el dock siempre visible (`layer_surface` con *scope* `"dock"`).
- Interruptor **Mostrar vistas previas de ventanas** en `neonpear-dock-settings` traducido a los 9 idiomas soportados.
- **Redimensionado estilo macOS**: arrastrar la barra separadora del dock con cursor de redimensionado ajusta el tamaño de los iconos en vivo.

### Corregido y mejorado
- Optimización de memoria en la captura de miniaturas mediante hilo trabajador y lector de *pipe* persistentes con `malloc_trim(0)` y reutilización de textura `wgpu`, manteniendo el consumo de RAM estable tras múltiples *hovers*.
- Corregido el modo multi-monitor **Seguir al cursor** en KDE Plasma 6 / Wayland.

## [0.6.0] - 2026-11-29
### Añadido
- Soporte **multi-monitor**: selector de monitor específico o modo **Seguir al cursor** en `neonpear-dock-settings` (detección automática vía `kscreen-doctor` con respaldo en `/sys/class/drm`), cambio en caliente recreando la superficie Wayland sin reiniciar el dock y acceso rápido en el menú contextual cuando hay más de un monitor conectado.
- Optimización de memoria en `neonpear-dock-settings`: carga bajo demanda de fuentes cirílicas y CJK según el idioma activo y caché de detección de monitores (~100 MB menos de RAM privada).
- Ordenación del contenido de carpetas fijadas (**por nombre**, **por fecha de modificación** o **por tipo**) desde el menú contextual, con persistencia por carpeta y traducción a los 9 idiomas.
- Navegación por teclado en *popovers* de carpetas: **Backspace** para volver a la carpeta anterior y **Escape** para cerrar.
- Navegación dentro de subcarpetas en los modos **Cuadrícula (Grid)** y **Lista (List)** con historial de rutas (`nav_stack`) y botón **Atrás** traducido a los 9 idiomas soportados.
- Ícono SVG dedicado `arrow_list_folder.svg` con tinte dinámico adaptado al tema (claro, oscuro y personalizado) para subcarpetas en modo Lista y espejado horizontalmente en el botón **Atrás**.
- Detección automática de fuentes variables (tabla OpenType `fvar`) en `dock-render`: cuando la tipografía del sistema es variable, busca variantes estáticas equivalentes (`:variable=false`) para preservar el peso `Medium`/`Bold` en `cosmic-text`.

### Corregido y mejorado
- Ajuste de tamaño tipográfico en filas de Lista (`14.2 * scale`) y desplazamiento del título en Cuadrícula para evitar empalmes con el botón **Atrás**.

## [0.5.5] - 2026-11-25
### Añadido
- Modos de vista **Cuadrícula (Grid)** y **Lista (List)** para carpetas fijadas en el dock, además de Abanico y Automático.
- Desenfoque nativo de Wayland (KWin / `ext-background-effect`) y adopción del tinte personalizado (`GlassTheme::Custom`) en los *popovers* de carpetas.

### Corregido y mejorado
- Alineación del dock vertical (Izquierda/Derecha) y cobertura completa de `input_region` con puente continuo hacia la píldora para evitar cierres prematuros.
- Cierre automático del *popover* de carpeta al hacer clic derecho para abrir el menú contextual.
- Liberación automática de texturas y buffers en GPU al cerrar los *stacks*.

## [0.5.0] - 2026-11-25
### Añadido
- **Fan Stack estilo macOS acelerado por GPU (`wgpu`)**: carpetas fijadas en el dock que se despliegan en abanico a 60 fps con animación *ease-out*, cápsulas de texto rotadas, tamaño dinámico ligado a `icon_size`, soporte en las 4 posiciones y traducción en los 9 idiomas soportados (`i18n`).
- Soporte dinámico de **unidades USB montadas** vía `UDisks2` con menú contextual para abrir y expulsar.
- Metadatos **AppStream** (`io.github.vicl89.neonpear-dock.metainfo.xml`) para integración con KDE Discover y flujo de GitHub Actions para adjuntar paquetes RPM a los releases.

### Corregido y mejorado
- Preservación de `pinned_folders` al guardar cambios desde `neonpear-dock-settings`.
- Reducción de uso de CPU en el monitor de papelera ignorando eventos `inotify` no mutantes.

## [0.4.0] - 2026-11-24
### Añadido
- Soporte multiidioma (**i18n**) en 9 idiomas: Español (`es`), Inglés (`en`), Francés (`fr`), Italiano (`it`), Portugués (`pt`), Chino (`zh`), Japonés (`ja`), Coreano (`ko`) y Ruso (`ru`), con detección automática del *locale* (`LC_ALL` / `LC_MESSAGES` / `LANG`), selector manual en `neonpear-dock-settings` y respaldo tipográfico CJK/cirílico vía `fc-match`.
- Bloqueo de instancia única y acción *Salir de NeonPear Dock* en el menú contextual.
- Empaquetado SRPM con crates *vendored* para Fedora COPR y pipeline CI en GitHub Actions (`cargo test --workspace` y `cargo clippy`) con badge de estado en `README.md`.
- Tests unitarios ampliados en `dock-core` cubriendo *hit-testing* en las 4 posiciones, magnificación, animación de rebote, auto-ocultado e i18n (12 tests en total).

## [0.3.0] - 2026-11-24
### Añadido
- Pestaña **Acerca de** en `neonpear-dock-settings` con versión, licencia MIT, enlaces a GitHub/PayPal y botón para copiar el correo de contacto.
- Suite inicial de tests unitarios en `dock-core` (auto-escalado, geometría en 4 posiciones y menús contextuales).
- Hoja de ruta oficial del proyecto en `ROADMAP.md`.

### Cambiado
- Empaquetado estable RPM (`0.3.0-1`) listo para instalación en Fedora con KDE Plasma 6.

## [0.3.0-beta.5] - 2026-11-23
### Añadido
- Soporte completo para posiciones **Izquierda** y **Derecha** en Wayland.
- **Tooltips** y **menús contextuales** adaptados a las 4 direcciones (Abajo, Arriba, Izquierda, Derecha) con flecha direccional y animación elástica alineada al eje activo.
- **Auto-escalado proporcional:** ajuste automático en memoria de `icon_size`, `max_icon_size`, `icon_spacing` y rellenos cuando el dock supera el 94% del eje lógico del monitor activo, sin modificar `config.toml`.

### Corregido
- Puente continuo de región de entrada (*input-region bridging*) entre los íconos y el menú contextual para evitar cierres prematuros al desplazar el cursor.
- Límite del eje principal del lienzo Wayland al tamaño lógico del monitor para evitar recortes de superficie.

## [0.3.0-beta.4] - 2026-11-22
### Cambiado
- Preparación de empaquetado RPM `0.3.0-0.4.beta4` para Fedora con reemplazo limpio de instalaciones previas de `glassdock`.

## [0.3.0-beta.3] - 2026-11-22
### Cambiado
- Renombrado oficial del proyecto de **Glassdock** a **NeonPear Dock**.
- Integración del ícono oficial `NeonPearDock.svg` y lanzadores `.desktop` actualizados para el dock y el panel de configuración.

### Corregido
- Ajuste del `app_id` de Wayland en `neonpear-dock-settings` para que KDE Plasma muestre el ícono correcto en la barra de tareas y el selector de ventanas.

## [0.1.0 – 0.3.0-beta.2] (Etapa Glassdock)
### Añadido
- Arquitectura modular en Rust (`dock-core`, `dock-render`, `dock-wayland`, `dock-daemon`, `dock-settings`).
- Renderizado nativo en Wayland con `wgpu` y efecto cristal (*blur*) integrado con KWin.
- Magnificación suave de íconos, animación de rebote (*bounce*), indicadores de aplicaciones activas y badges de notificación.
- Espaciadores personalizables, modo de aplicaciones activas y botón opcional tipo Launchpad.
- Modo de ocultado inteligente (*dodge windows* / *auto-hide*) y aplicación gráfica de configuración en caliente.
- Empaquetado inicial en formato `.rpm` para Fedora.
