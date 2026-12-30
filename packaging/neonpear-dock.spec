Name:           neonpear-dock
Version:        1.4.0
Release:        1%{?dist}
Summary:        Dock Wayland moderno con efecto cristal para KDE Plasma
License:        MIT
URL:            https://github.com/vicl89/neonpear-dock
Packager:       FVidriales <fernando.vidriales.89@gmail.com>
Obsoletes:      glassdock <= 0.3.0

Source0:        %{url}/archive/v%{version}/%{name}-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.xz

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  pkgconf-pkg-config
BuildRequires:  wayland-devel
BuildRequires:  libxkbcommon-devel
BuildRequires:  fontconfig-devel
BuildRequires:  mesa-libGL-devel

%global debug_package %{nil}

%description
NeonPear Dock es un dock nativo para Wayland y KDE Plasma escrito en Rust con
magnificación suave, efecto blur, espaciadores personalizables, modo de
aplicaciones activas y botón opcional tipo Launchpad.

%prep
%autosetup -n %{name}-%{version}
tar -xf %{SOURCE1}
mkdir -p .cargo
cat <<'EOF' > .cargo/config.toml
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF

%build
cargo build --release --workspace --offline --locked

%install
install -Dm755 target/release/neonpear-dock %{buildroot}%{_bindir}/neonpear-dock
install -Dm755 target/release/neonpear-dock-settings %{buildroot}%{_bindir}/neonpear-dock-settings
install -Dm644 packaging/neonpear-dock.desktop %{buildroot}%{_sysconfdir}/xdg/autostart/neonpear-dock.desktop
install -Dm644 packaging/neonpear-dock.desktop %{buildroot}%{_datadir}/applications/neonpear-dock.desktop
install -Dm644 packaging/neonpear-dock-settings.desktop %{buildroot}%{_datadir}/applications/neonpear-dock-settings.desktop
install -Dm644 assets/NeonPearDock.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/NeonPearDock.svg
install -Dm644 packaging/io.github.vicl89.neonpear-dock.metainfo.xml %{buildroot}%{_datadir}/metainfo/io.github.vicl89.neonpear-dock.metainfo.xml

%files
%{_bindir}/neonpear-dock
%{_bindir}/neonpear-dock-settings
%{_sysconfdir}/xdg/autostart/neonpear-dock.desktop
%{_datadir}/applications/neonpear-dock.desktop
%{_datadir}/applications/neonpear-dock-settings.desktop
%{_datadir}/icons/hicolor/scalable/apps/NeonPearDock.svg
%{_datadir}/metainfo/io.github.vicl89.neonpear-dock.metainfo.xml

%changelog
* Wed Dec 30 2026 FVidriales <fernando.vidriales.89@gmail.com> - 1.4.0-1
- Separador compacto (50 % del ancho de ícono), vistas previas de ventanas +20 % con marco cristal unificado y corrección de lanzamiento en KDE Discover
- Tema de cristal adaptativo al fondo de pantalla de KDE Plasma orientado a eventos con polaridad clara/oscura automática en los 9 idiomas
- Vista previa multimedia MPRIS2 al pasar el cursor sobre reproductores de música con portada redondeada, metadatos, barra de progreso y controles de reproducción (0 % CPU en reposo)

* Tue Dec 29 2026 FVidriales <fernando.vidriales.89@gmail.com> - 1.3.0-1
- Filtrado opcional de aplicaciones y ventanas por Actividad actual de KDE Plasma vía org.kde.ActivityManager (D-Bus) y org_kde_plasma_window, con ajuste en los 9 idiomas

* Tue Dec 29 2026 FVidriales <fernando.vidriales.89@gmail.com> - 1.2.0-1
- Barras de progreso minimalistas aceleradas por GPU sobre íconos vía com.canonical.Unity.LauncherEntry
- Acción configurable para el clic central sobre aplicaciones (nueva instancia, cerrar ventana activa, minimizar todas o ninguna) en los 9 idiomas

* Tue Dec 22 2026 FVidriales <fernando.vidriales.89@gmail.com> - 1.1.1-1
- Corregir pico de CPU (~99%) ante ráfagas de eventos de KWin añadiendo caché en memoria en AppCatalog (limpiada en recarga de tema de íconos)

* Tue Dec 22 2026 FVidriales <fernando.vidriales.89@gmail.com> - 1.1.0-1
- Tipografía configurable (tamaño, peso real vía fc-list, cursiva y subrayado) para tooltips y stacks
- Escala configurable de miniaturas de ventana (100%-150%) con captura proporcional
- Recarga en vivo de temas de íconos vía inotify y mejor resolución de íconos temáticos
- Mejoras de proporciones, disposición y contraste en neonpear-dock-settings

* Sat Dec 19 2026 FVidriales <fernando.vidriales.89@gmail.com> - 1.0.1-1
- Initialize Vulkan backend first with fallback to GL, eliminating libgallium overhead
- Map system fonts via fontdb::Source::File and 8 KB SFNT header probe, cutting Private_Dirty from ~42 MB to ~9.3 MB

* Sat Dec 19 2026 FVidriales <fernando.vidriales.89@gmail.com> - 1.0.0-1
- Stable 1.0.0 release: full workspace modularization, GPU MemoryHints::MemoryUsage, strict clippy CI, and 43 unit tests

* Mon Dec 14 2026 FVidriales <fernando.vidriales.89@gmail.com> - 0.9.0-1
- Add native fractional HiDPI scaling via wp_fractional_scale_v1 and wp_viewport
- Improve Wayland resilience across output hotplug, layer close, and per-surface events
- Freeze config.toml v1 schema with legacy auto_hide migration and range sanitization
- Cap GPU icon texture cache, free closed menu textures, and flush font caches on reload
- Add CI checks for AppStream/desktop metadata and 9-language translation coverage

* Mon Dec 14 2026 FVidriales <fernando.vidriales.89@gmail.com> - 0.8.0-1
- Add optional virtual desktop window filtering (org_kde_plasma_virtual_desktop_management)
- Add keyboard navigation (arrow keys, Enter, BackSpace, Escape) in Grid and List Stacks
- Add asynchronous background thumbnail loading for folder Stacks
- Polish Stack rendering with antialiased Fan edges, rounded image thumbnails, and subtle shadows

* Wed Dec 09 2026 FVidriales <fernando.vidriales.89@gmail.com> - 0.7.0-1
- Window previews on hover with live KWin ScreenShot2 thumbnails and close button
- Native KWin Aero Peek (HighlightWindow) on preview hover keeping the dock visible
- Window previews toggle in neonpear-dock-settings (9 languages)
- macOS-style dock resizing via separator drag and multi-monitor follow-cursor fix

* Sun Nov 29 2026 FVidriales <fernando.vidriales.89@gmail.com> - 0.6.0-1
- Folder sorting (Name, Date Modified, Type) and Backspace/Escape navigation
- Multi-monitor support (specific monitor or follow-cursor) with hot surface recreation
- On-demand CJK/Cyrillic font loading in neonpear-dock-settings (~100 MB RAM reduction)

* Wed Nov 25 2026 FVidriales <fernando.vidriales.89@gmail.com> - 0.5.5-1
- Add Grid and List folder stack view modes with Wayland blur and custom tint support
- Fix vertical dock alignment and input region handling for folder popovers
- Free GPU stack sprites and buffers when popovers close

* Wed Nov 25 2026 FVidriales <fernando.vidriales.89@gmail.com> - 0.5.0-2
- Incluir io.github.vicl89.neonpear-dock.metainfo.xml en %files del paquete RPM

* Wed Nov 25 2026 FVidriales <fernando.vidriales.89@gmail.com> - 0.5.0-1
- Fan Stack estilo macOS acelerado por GPU en las 4 posiciones del dock
- Soporte dinámico de unidades USB (UDisks2) y metadatos AppStream para KDE Discover
- Traducción completa del Fan Stack en 9 idiomas y preservación de carpetas fijadas

* Tue Nov 24 2026 FVidriales <fernando.vidriales.89@gmail.com> - 0.4.0-2
- Compilación desde código fuente (SRPM) con dependencias empaquetadas para Fedora COPR
