use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    Es,
    En,
    Fr,
    It,
    Pt,
    Zh,
    Ja,
    Ko,
    Ru,
}

impl Language {
    pub const ALL: &'static [Language] = &[
        Language::Auto,
        Language::Es,
        Language::En,
        Language::Fr,
        Language::It,
        Language::Pt,
        Language::Zh,
        Language::Ja,
        Language::Ko,
        Language::Ru,
    ];

    /// Nombre nativo para mostrar en el selector de idioma.
    pub fn native_name(self, ui_lang: Language) -> &'static str {
        match self {
            Language::Auto => match ui_lang.resolve() {
                Language::Es | Language::Pt => "Automático (Sistema)",
                Language::En | Language::Auto => "Automatic (System)",
                Language::Fr => "Automatique (Système)",
                Language::It => "Automatico (Sistema)",
                Language::Zh => "自动（系统）",
                Language::Ja => "自動（システム）",
                Language::Ko => "자동 (시스템)",
                Language::Ru => "Автоматически (Система)",
            },
            Language::Es => "Español",
            Language::En => "English",
            Language::Fr => "Français",
            Language::It => "Italiano",
            Language::Pt => "Português",
            Language::Zh => "中文",
            Language::Ja => "日本語",
            Language::Ko => "한국어",
            Language::Ru => "Русский",
        }
    }

    /// Resuelve `Auto` inspeccionando las variables de entorno del sistema.
    pub fn resolve(self) -> Language {
        if self != Language::Auto {
            return self;
        }
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(var) {
                if let Some(lang) = Self::from_locale(&val) {
                    return lang;
                }
            }
        }
        Language::En
    }

    pub fn from_locale(locale: &str) -> Option<Language> {
        let code = locale
            .trim()
            .split(['_', '-', '.', '@'])
            .next()?
            .to_ascii_lowercase();
        match code.as_str() {
            "es" => Some(Language::Es),
            "en" => Some(Language::En),
            "fr" => Some(Language::Fr),
            "it" => Some(Language::It),
            "pt" => Some(Language::Pt),
            "zh" => Some(Language::Zh),
            "ja" => Some(Language::Ja),
            "ko" => Some(Language::Ko),
            "ru" => Some(Language::Ru),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MenuStrings {
    pub new_window: &'static str,
    pub open: &'static str,
    pub unpin: &'static str,
    pub pin: &'static str,
    pub remove_recent: &'static str,
    pub close: &'static str,
    pub force_quit: &'static str,
    pub remove_spacer: &'static str,
    pub open_launcher: &'static str,
    pub hide_launchpad: &'static str,
    pub show_launchpad: &'static str,
    pub open_trash: &'static str,
    pub open_drive: &'static str,
    pub back: &'static str,
    pub sort_name: &'static str,
    pub sort_date: &'static str,
    pub sort_type: &'static str,
    pub monitor_follow_cursor: &'static str,
    pub eject_drive: &'static str,
    pub unpin_folder: &'static str,
    pub view_auto: &'static str,
    pub view_fan: &'static str,
    pub view_grid: &'static str,
    pub view_list: &'static str,
    pub empty_folder: &'static str,
    pub fan_items_in_folder: &'static str,
    pub empty_trash: &'static str,
    pub dock_settings: &'static str,
    pub quit_dock: &'static str,
    pub disable_autohide: &'static str,
    pub enable_autohide: &'static str,
    pub disable_magnification: &'static str,
    pub enable_magnification: &'static str,
    pub hide_recent_apps: &'static str,
    pub show_recent_apps: &'static str,
    pub show_all_apps: &'static str,
    pub active_apps_only: &'static str,
    pub add_spacer: &'static str,
}

pub fn menu_strings(lang: Language) -> MenuStrings {
    match lang.resolve() {
        Language::Es => MenuStrings {
            new_window: "Nueva ventana",
            open: "Abrir",
            unpin: "Quitar del dock",
            pin: "Fijar en el dock",
            remove_recent: "Quitar de recientes",
            close: "Cerrar",
            force_quit: "Forzar salida",
            remove_spacer: "Quitar espaciador",
            open_launcher: "Abrir lanzador de aplicaciones",
            hide_launchpad: "Ocultar botón Launchpad",
            show_launchpad: "Mostrar botón Launchpad",
            open_trash: "Abrir Papelera",
            open_drive: "Abrir",
            back: "Atrás",
            sort_name: "Ordenar por nombre",
            sort_date: "Ordenar por fecha",
            sort_type: "Ordenar por tipo",
            monitor_follow_cursor: "Monitor: Seguir al cursor",
            eject_drive: "Expulsar",
            unpin_folder: "Quitar carpeta del dock",
            view_auto: "Vista: Automática",
            view_fan: "Vista: Abanico",
            view_grid: "Vista: Cuadrícula",
            view_list: "Vista: Lista",
            empty_folder: "(Carpeta vacía)",
            fan_items_in_folder: "{count} elementos en {folder}",
            empty_trash: "Vaciar Papelera",
            dock_settings: "Configuración de NeonPear Dock…",
            quit_dock: "Cerrar NeonPear Dock",
            disable_autohide: "Desactivar ocultamiento automático",
            enable_autohide: "Activar ocultamiento automático",
            disable_magnification: "Desactivar ampliación",
            enable_magnification: "Activar ampliación",
            hide_recent_apps: "Ocultar aplicaciones recientes",
            show_recent_apps: "Mostrar aplicaciones recientes",
            show_all_apps: "Mostrar todas las aplicaciones",
            active_apps_only: "Solo aplicaciones activas",
            add_spacer: "Añadir espaciador",
        },
        Language::En | Language::Auto => MenuStrings {
            new_window: "New window",
            open: "Open",
            unpin: "Remove from dock",
            pin: "Pin to dock",
            remove_recent: "Remove from recent",
            close: "Close",
            force_quit: "Force quit",
            remove_spacer: "Remove spacer",
            open_launcher: "Open application launcher",
            hide_launchpad: "Hide Launchpad button",
            show_launchpad: "Show Launchpad button",
            open_trash: "Open Trash",
            open_drive: "Open",
            back: "Back",
            sort_name: "Sort by Name",
            sort_date: "Sort by Date Modified",
            sort_type: "Sort by Type",
            monitor_follow_cursor: "Monitor: Follow cursor",
            eject_drive: "Eject",
            unpin_folder: "Remove folder from dock",
            view_auto: "View: Automatic",
            view_fan: "View: Fan",
            view_grid: "View: Grid",
            view_list: "View: List",
            empty_folder: "(Empty folder)",
            fan_items_in_folder: "{count} items in {folder}",
            empty_trash: "Empty Trash",
            dock_settings: "NeonPear Dock Settings…",
            quit_dock: "Quit NeonPear Dock",
            disable_autohide: "Disable auto-hide",
            enable_autohide: "Enable auto-hide",
            disable_magnification: "Disable magnification",
            enable_magnification: "Enable magnification",
            hide_recent_apps: "Hide recent applications",
            show_recent_apps: "Show recent applications",
            show_all_apps: "Show all applications",
            active_apps_only: "Active applications only",
            add_spacer: "Add spacer",
        },
        Language::Fr => MenuStrings {
            new_window: "Nouvelle fenêtre",
            open: "Ouvrir",
            unpin: "Retirer du dock",
            pin: "Épingler au dock",
            remove_recent: "Retirer des récents",
            close: "Fermer",
            force_quit: "Forcer à quitter",
            remove_spacer: "Supprimer l'espaceur",
            open_launcher: "Ouvrir le lanceur d'applications",
            hide_launchpad: "Masquer le bouton Launchpad",
            show_launchpad: "Afficher le bouton Launchpad",
            open_trash: "Ouvrir la corbeille",
            open_drive: "Ouvrir",
            back: "Retour",
            sort_name: "Trier par nom",
            sort_date: "Trier par date",
            sort_type: "Trier par type",
            monitor_follow_cursor: "Écran : Suivre le curseur",
            eject_drive: "Éjecter",
            unpin_folder: "Retirer le dossier du dock",
            view_auto: "Vue : Automatique",
            view_fan: "Vue : Éventail",
            view_grid: "Vue : Grille",
            view_list: "Vue : Liste",
            empty_folder: "(Dossier vide)",
            fan_items_in_folder: "{count} éléments dans {folder}",
            empty_trash: "Vider la corbeille",
            dock_settings: "Paramètres de NeonPear Dock…",
            quit_dock: "Quitter NeonPear Dock",
            disable_autohide: "Désactiver le masquage automatique",
            enable_autohide: "Activer le masquage automatique",
            disable_magnification: "Désactiver l'agrandissement",
            enable_magnification: "Activer l'agrandissement",
            hide_recent_apps: "Masquer les applications récentes",
            show_recent_apps: "Afficher les applications récentes",
            show_all_apps: "Afficher toutes les applications",
            active_apps_only: "Applications actives uniquement",
            add_spacer: "Ajouter un espaceur",
        },
        Language::It => MenuStrings {
            new_window: "Nuova finestra",
            open: "Apri",
            unpin: "Rimuovi dal dock",
            pin: "Fissa nel dock",
            remove_recent: "Rimuovi dai recenti",
            close: "Chiudi",
            force_quit: "Uscita forzata",
            remove_spacer: "Rimuovi spaziatore",
            open_launcher: "Apri lanciatore applicazioni",
            hide_launchpad: "Nascondi pulsante Launchpad",
            show_launchpad: "Mostra pulsante Launchpad",
            open_trash: "Apri Cestino",
            open_drive: "Apri",
            back: "Indietro",
            sort_name: "Ordina per nome",
            sort_date: "Ordina per data",
            sort_type: "Ordina per tipo",
            monitor_follow_cursor: "Monitor: Segui il cursore",
            eject_drive: "Espelli",
            unpin_folder: "Rimuovi cartella dal dock",
            view_auto: "Vista: Automatica",
            view_fan: "Vista: Ventaglio",
            view_grid: "Vista: Griglia",
            view_list: "Vista: Elenco",
            empty_folder: "(Cartella vuota)",
            fan_items_in_folder: "{count} elementi in {folder}",
            empty_trash: "Svuota Cestino",
            dock_settings: "Impostazioni di NeonPear Dock…",
            quit_dock: "Chiudi NeonPear Dock",
            disable_autohide: "Disattiva scomparsa automatica",
            enable_autohide: "Attiva scomparsa automatica",
            disable_magnification: "Disattiva ingrandimento",
            enable_magnification: "Attiva ingrandimento",
            hide_recent_apps: "Nascondi app recenti",
            show_recent_apps: "Mostra app recenti",
            show_all_apps: "Mostra tutte le applicazioni",
            active_apps_only: "Solo applicazioni attive",
            add_spacer: "Aggiungi spaziatore",
        },
        Language::Pt => MenuStrings {
            new_window: "Nova janela",
            open: "Abrir",
            unpin: "Remover do dock",
            pin: "Fixar no dock",
            remove_recent: "Remover dos recentes",
            close: "Fechar",
            force_quit: "Forçar encerramento",
            remove_spacer: "Remover espaçador",
            open_launcher: "Abrir lançador de aplicativos",
            hide_launchpad: "Ocultar botão Launchpad",
            show_launchpad: "Mostrar botão Launchpad",
            open_trash: "Abrir Lixeira",
            open_drive: "Abrir",
            back: "Voltar",
            sort_name: "Ordenar por nome",
            sort_date: "Ordenar por data",
            sort_type: "Ordenar por tipo",
            monitor_follow_cursor: "Monitor: Seguir o cursor",
            eject_drive: "Ejetar",
            unpin_folder: "Remover pasta do dock",
            view_auto: "Visualização: Automática",
            view_fan: "Visualização: Leque",
            view_grid: "Visualização: Grade",
            view_list: "Visualização: Lista",
            empty_folder: "(Pasta vazia)",
            fan_items_in_folder: "{count} itens em {folder}",
            empty_trash: "Esvaziar Lixeira",
            dock_settings: "Configurações do NeonPear Dock…",
            quit_dock: "Sair do NeonPear Dock",
            disable_autohide: "Desativar ocultação automática",
            enable_autohide: "Ativar ocultação automática",
            disable_magnification: "Desativar ampliação",
            enable_magnification: "Ativar ampliação",
            hide_recent_apps: "Ocultar aplicativos recentes",
            show_recent_apps: "Mostrar aplicativos recentes",
            show_all_apps: "Mostrar todos os aplicativos",
            active_apps_only: "Apenas aplicativos ativos",
            add_spacer: "Adicionar espaçador",
        },
        Language::Zh => MenuStrings {
            new_window: "新建窗口",
            open: "打开",
            unpin: "从程序坞移除",
            pin: "固定到程序坞",
            remove_recent: "从最近移除",
            close: "关闭",
            force_quit: "强制退出",
            remove_spacer: "移除分隔符",
            open_launcher: "打开应用启动器",
            hide_launchpad: "隐藏启动台按钮",
            show_launchpad: "显示启动台按钮",
            open_trash: "打开回收站",
            open_drive: "打开",
            back: "返回",
            sort_name: "按名称排序",
            sort_date: "按修改日期排序",
            sort_type: "按类型排序",
            monitor_follow_cursor: "显示器：跟随光标",
            eject_drive: "弹出",
            unpin_folder: "从程序坞移除文件夹",
            view_auto: "视图：自动",
            view_fan: "视图：扇形",
            view_grid: "视图：网格",
            view_list: "视图：列表",
            empty_folder: "(空文件夹)",
            fan_items_in_folder: "{folder} 中有 {count} 项",
            empty_trash: "清空回收站",
            dock_settings: "NeonPear Dock 设置…",
            quit_dock: "退出 NeonPear Dock",
            disable_autohide: "禁用自动隐藏",
            enable_autohide: "启用自动隐藏",
            disable_magnification: "禁用放大效果",
            enable_magnification: "启用放大效果",
            hide_recent_apps: "隐藏最近使用的应用",
            show_recent_apps: "显示最近使用的应用",
            show_all_apps: "显示所有应用",
            active_apps_only: "仅显示活动应用",
            add_spacer: "添加分隔符",
        },
        Language::Ja => MenuStrings {
            new_window: "新しいウィンドウ",
            open: "開く",
            unpin: "ドックから削除",
            pin: "ドックに固定",
            remove_recent: "最近使った項目から削除",
            close: "閉じる",
            force_quit: "強制終了",
            remove_spacer: "スペーサーを削除",
            open_launcher: "アプリランチャーを開く",
            hide_launchpad: "Launchpadボタンを隠す",
            show_launchpad: "Launchpadボタンを表示",
            open_trash: "ゴミ箱を開く",
            open_drive: "開く",
            back: "戻る",
            sort_name: "名前で並べ替え",
            sort_date: "更新日で並べ替え",
            sort_type: "種類で並べ替え",
            monitor_follow_cursor: "モニター：カーソルを追従",
            eject_drive: "取り出す",
            unpin_folder: "ドックからフォルダを削除",
            view_auto: "表示: 自動",
            view_fan: "表示: ファン",
            view_grid: "表示: グリッド",
            view_list: "表示: リスト",
            empty_folder: "(空のフォルダ)",
            fan_items_in_folder: "{folder} 内に {count} 項目",
            empty_trash: "ゴミ箱を空にする",
            dock_settings: "NeonPear Dock の設定…",
            quit_dock: "NeonPear Dock を終了",
            disable_autohide: "自動非表示を無効化",
            enable_autohide: "自動非表示を有効化",
            disable_magnification: "拡大表示を無効化",
            enable_magnification: "拡大表示を有効化",
            hide_recent_apps: "最近使ったアプリを隠す",
            show_recent_apps: "最近使ったアプリを表示",
            show_all_apps: "すべてのアプリを表示",
            active_apps_only: "起動中のアプリのみ",
            add_spacer: "スペーサーを追加",
        },
        Language::Ko => MenuStrings {
            new_window: "새 창",
            open: "열기",
            unpin: "독에서 제거",
            pin: "독에 고정",
            remove_recent: "최근 항목에서 제거",
            close: "닫기",
            force_quit: "강제 종료",
            remove_spacer: "구분 공간 제거",
            open_launcher: "앱 실행기 열기",
            hide_launchpad: "Launchpad 버튼 숨기기",
            show_launchpad: "Launchpad 버튼 표시",
            open_trash: "휴지통 열기",
            open_drive: "열기",
            back: "뒤로",
            sort_name: "이름순 정렬",
            sort_date: "수정 날짜순 정렬",
            sort_type: "유형순 정렬",
            monitor_follow_cursor: "모니터: 커서 따라가기",
            eject_drive: "꺼내기",
            unpin_folder: "독에서 폴더 제거",
            view_auto: "보기: 자동",
            view_fan: "보기: 부채꼴",
            view_grid: "보기: 격자",
            view_list: "보기: 목록",
            empty_folder: "(빈 폴더)",
            fan_items_in_folder: "{folder}에 {count}개 항목",
            empty_trash: "휴지통 비우기",
            dock_settings: "NeonPear Dock 설정…",
            quit_dock: "NeonPear Dock 종료",
            disable_autohide: "자동 숨기기 비활성화",
            enable_autohide: "자동 숨기기 활성화",
            disable_magnification: "확대 효과 비활성화",
            enable_magnification: "확대 효과 활성화",
            hide_recent_apps: "최근 앱 숨기기",
            show_recent_apps: "최근 앱 표시",
            show_all_apps: "모든 앱 표시",
            active_apps_only: "실행 중인 앱만 표시",
            add_spacer: "구분 공간 추가",
        },
        Language::Ru => MenuStrings {
            new_window: "Новое окно",
            open: "Открыть",
            unpin: "Убрать из дока",
            pin: "Закрепить в доке",
            remove_recent: "Убрать из недавних",
            close: "Закрыть",
            force_quit: "Принудительно завершить",
            remove_spacer: "Удалить разделитель",
            open_launcher: "Открыть меню приложений",
            hide_launchpad: "Скрыть кнопку Launchpad",
            show_launchpad: "Показать кнопку Launchpad",
            open_trash: "Открыть корзину",
            open_drive: "Открыть",
            back: "Назад",
            sort_name: "Сортировать по имени",
            sort_date: "Сортировать по дате",
            sort_type: "Сортировать по типу",
            monitor_follow_cursor: "Монитор: следовать за курсором",
            eject_drive: "Извлечь",
            unpin_folder: "Убрать папку с дока",
            view_auto: "Вид: Авто",
            view_fan: "Вид: Веер",
            view_grid: "Вид: Сетка",
            view_list: "Вид: Список",
            empty_folder: "(Пустая папка)",
            fan_items_in_folder: "{count} элем. в {folder}",
            empty_trash: "Очистить корзину",
            dock_settings: "Настройки NeonPear Dock…",
            quit_dock: "Закрыть NeonPear Dock",
            disable_autohide: "Отключить автоскрытие",
            enable_autohide: "Включить автоскрытие",
            disable_magnification: "Отключить увеличение",
            enable_magnification: "Включить увеличение",
            hide_recent_apps: "Скрыть недавние приложения",
            show_recent_apps: "Показать недавние приложения",
            show_all_apps: "Показать все приложения",
            active_apps_only: "Только активные приложения",
            add_spacer: "Добавить разделитель",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_nine_locales() {
        assert_eq!(Language::from_locale("es_MX.UTF-8"), Some(Language::Es));
        assert_eq!(Language::from_locale("en_US.UTF-8"), Some(Language::En));
        assert_eq!(Language::from_locale("fr_FR.UTF-8"), Some(Language::Fr));
        assert_eq!(Language::from_locale("it_IT"), Some(Language::It));
        assert_eq!(Language::from_locale("pt_BR.UTF-8"), Some(Language::Pt));
        assert_eq!(Language::from_locale("zh_CN.UTF-8"), Some(Language::Zh));
        assert_eq!(Language::from_locale("ja_JP.UTF-8"), Some(Language::Ja));
        assert_eq!(Language::from_locale("ko_KR.UTF-8"), Some(Language::Ko));
        assert_eq!(Language::from_locale("ru_RU.UTF-8"), Some(Language::Ru));
        assert_eq!(Language::from_locale("C.UTF-8"), None);
    }

    #[test]
    fn all_languages_have_non_empty_menu_strings() {
        for &lang in Language::ALL {
            let MenuStrings {
                new_window,
                open,
                unpin,
                pin,
                remove_recent,
                close,
                force_quit,
                remove_spacer,
                open_launcher,
                hide_launchpad,
                show_launchpad,
                open_trash,
                open_drive,
                back,
                sort_name,
                sort_date,
                sort_type,
                monitor_follow_cursor,
                eject_drive,
                unpin_folder,
                view_auto,
                view_fan,
                view_grid,
                view_list,
                empty_folder,
                fan_items_in_folder,
                empty_trash,
                dock_settings,
                quit_dock,
                disable_autohide,
                enable_autohide,
                disable_magnification,
                enable_magnification,
                hide_recent_apps,
                show_recent_apps,
                show_all_apps,
                active_apps_only,
                add_spacer,
            } = menu_strings(lang);

            let fields = [
                ("new_window", new_window),
                ("open", open),
                ("unpin", unpin),
                ("pin", pin),
                ("remove_recent", remove_recent),
                ("close", close),
                ("force_quit", force_quit),
                ("remove_spacer", remove_spacer),
                ("open_launcher", open_launcher),
                ("hide_launchpad", hide_launchpad),
                ("show_launchpad", show_launchpad),
                ("open_trash", open_trash),
                ("open_drive", open_drive),
                ("back", back),
                ("sort_name", sort_name),
                ("sort_date", sort_date),
                ("sort_type", sort_type),
                ("monitor_follow_cursor", monitor_follow_cursor),
                ("eject_drive", eject_drive),
                ("unpin_folder", unpin_folder),
                ("view_auto", view_auto),
                ("view_fan", view_fan),
                ("view_grid", view_grid),
                ("view_list", view_list),
                ("empty_folder", empty_folder),
                ("fan_items_in_folder", fan_items_in_folder),
                ("empty_trash", empty_trash),
                ("dock_settings", dock_settings),
                ("quit_dock", quit_dock),
                ("disable_autohide", disable_autohide),
                ("enable_autohide", enable_autohide),
                ("disable_magnification", disable_magnification),
                ("enable_magnification", enable_magnification),
                ("hide_recent_apps", hide_recent_apps),
                ("show_recent_apps", show_recent_apps),
                ("show_all_apps", show_all_apps),
                ("active_apps_only", active_apps_only),
                ("add_spacer", add_spacer),
            ];

            for (name, value) in fields {
                assert!(
                    !value.trim().is_empty(),
                    "Campo vacío `{name}` en MenuStrings para {lang:?}"
                );
            }
        }
    }

    #[test]
    fn all_languages_have_non_empty_native_names() {
        for &lang in Language::ALL {
            for &ui_lang in Language::ALL {
                assert!(
                    !lang.native_name(ui_lang).trim().is_empty(),
                    "native_name vacío para {lang:?} con UI {ui_lang:?}"
                );
            }
        }
    }
}

#[cfg(test)]
mod i18n_resolution_tests {
    use super::*;

    #[test]
    fn explicit_languages_resolve_to_themselves_and_auto_is_concrete() {
        for &lang in Language::ALL {
            let resolved = lang.resolve();
            assert_ne!(resolved, Language::Auto);
            if lang != Language::Auto {
                assert_eq!(resolved, lang);
            }
        }
    }

    #[test]
    fn unknown_and_empty_locales_return_none() {
        assert_eq!(Language::from_locale(""), None);
        assert_eq!(Language::from_locale("POSIX"), None);
        assert_eq!(Language::from_locale("xx_XX.UTF-8"), None);
    }
}
