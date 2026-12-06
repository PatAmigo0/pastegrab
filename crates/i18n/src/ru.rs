use crate::{
    Banner, Columns, Extension, FailureDialog, Failures, Fragment, MainMenu, Menu, NoPlan, Notices,
    Report, RowActions, SettingsDialog, Setup, States, Strings, Tray, Tutorial, Uninstall,
};

const KB: u64 = 1000;
const MB: u64 = 1000 * KB;
const GB: u64 = 1000 * MB;

/// Russian.
pub const RU: Strings = Strings {
    paste_hint: "Вставьте ссылку",
    analyze: "OK",
    download: "Скачать",
    save_to: "Сохранять в:",
    change_folder: "Изменить",
    clear: "Очистить список",
    help: "?",
    main_menu: MainMenu {
        button: "Меню ▾",
        settings: "Настройки",
        extension: "Расширение для браузера",
    },
    extension: Extension {
        folder: "Расширение pastegrab",
        title: "Расширение для браузера",
        steps: "Папка «Расширение pastegrab» сохранена в «Загрузки». Чтобы добавить расширение \
                в браузер:\n\n\
                1. Откройте в браузере адрес chrome://extensions\n\
                2. Включите «Режим разработчика»\n\
                3. Нажмите «Загрузить распакованное расширение» и выберите эту папку \
                в «Загрузках»\n\n\
                Не удаляйте папку, браузер берёт расширение из неё",
        failed: |reason| format!("Не удалось сохранить расширение в «Загрузки»: {reason}"),
    },
    columns: Columns {
        title: "Файл",
        state: "Состояние",
    },
    menu: Menu {
        open: "Открыть",
        show_in_folder: "Показать в папке",
        retry: "Повторить",
        details: "Почему не скачалось",
        cancel: "Отменить",
    },
    row_actions: RowActions {
        open: "Открыть",
        folder: "Папка",
        retry: "Повторить",
        why: "Почему?",
    },
    no_links: "В тексте нет ссылки",
    profiles: [
        "Видео",
        "Видео, лучшее качество",
        "Видео, малый размер",
        "Только звук",
        "Только звук, MP3",
        "Для анализа",
    ],
    profile_details: [
        "MP4, качество по размеру экрана",
        "MKV в наилучшем качестве, нужен VLC или MPC-HC",
        "MP4 не выше 480p, файл меньше",
        "Файл M4A",
        "Файл MP3",
        "MP4 с наибольшей частотой кадров, до 1080p",
    ],
    states: States {
        queued: "В очереди",
        probing: "Узнаю о видео",
        ready: "Готово к загрузке",
        downloading: "Загрузка",
        merging: "Сборка файла",
        converting: "Конвертация",
        done: "Готово",
        paused: "Пауза",
        cancelled: "Отменено",
    },
    ready_hint: "Выберите формат выше и нажмите «Скачать»",
    failures: Failures {
        engine_outdated: "Сайт изменился, нужно обновление",
        bot_wall: "Сайт не пускает программу",
        bot_check: "Сайт просит проверку «я не робот»",
        needs_login: "Нужен вход в аккаунт",
        unavailable: "Видео удалено или не найдено",
        geo_blocked: "Видео закрыто для вашей страны",
        drm_protected: "Видео защищено DRM",
        proxy_error: "Нет связи через прокси",
        bridge_unavailable: "Нет связи с браузером",
        not_started: "Трансляция ещё не началась",
        unsupported: "На странице нет видео",
        expired: "Ссылка устарела",
        network: "Нет связи с сайтом",
        disk_full: "На диске закончилось место",
        tool_broken: "Часть программы не запускается",
        no_format: "Нет подходящего формата",
        internal: "Не удалось скачать видео",
    },
    failure_hints: Failures {
        engine_outdated: "Проверьте обновления в настройках",
        bot_wall: "Повторите через браузер с VPN",
        bot_check: "Попробуйте позже или вход из браузера",
        needs_login: "Включите вход из браузера в настройках",
        unavailable: "Проверьте ссылку в браузере",
        geo_blocked: "Повторите через браузер с VPN",
        drm_protected: "Такие видео скачать нельзя",
        proxy_error: "Проверьте адрес прокси в настройках",
        bridge_unavailable: "Откройте браузер с расширением",
        not_started: "Повторите, когда начнётся эфир",
        unsupported: "Скопируйте ссылку на само видео",
        expired: "Нажмите «Повторить»",
        network: "Проверьте интернет или VPN",
        disk_full: "Освободите место или смените папку",
        tool_broken: "Установите pastegrab заново",
        no_format: "Попробуйте другой формат",
        internal: "Нажмите «Почему?» для подробностей",
    },
    failure_dialog: FailureDialog {
        title: "Почему не скачалось",
        advice: Failures {
            engine_outdated: "Сайт изменил способ отдачи видео. Откройте «Настройки» и нажмите «Проверить обновления». Если новой версии пока нет, скопируйте отчёт и отправьте разработчику",
            bot_wall: "Сайт не пускает программу с этого адреса. Откройте браузер с расширением pastegrab, включите в нём VPN и нажмите «Повторить». Если не помогло, смените в VPN страну",
            bot_check: "Сайт временно ограничил загрузки с этого адреса и просит подтвердить вход. Подождите немного, смените сервер VPN или выберите свой браузер в «Настройках» (раздел «Сеть и вход»)",
            needs_login: "Видео доступно только после входа на сайт. Откройте его в браузере, войдите в аккаунт и выберите этот браузер в «Настройках» (раздел «Сеть и вход»). Если выбран Chrome, перед повтором закройте окно браузера",
            unavailable: "Видео удалили, сделали приватным или ссылка введена с ошибкой. Откройте ссылку в браузере, чтобы проверить, доступно ли видео",
            geo_blocked: "Правообладатель или сайт закрыл это видео для вашей страны. Откройте браузер с расширением pastegrab, включите в нём VPN другой страны и нажмите «Повторить»",
            drm_protected: "Видео зашифровано системой защиты DRM. Такие трансляции и фильмы pastegrab не скачивает",
            proxy_error: "Не удалось подключиться через указанный прокси. Проверьте, запущена ли программа VPN или прокси и верен ли адрес в «Настройках» (раздел «Сеть и вход»). Для потоков HLS и фрагментов лучше указывать http://, а не socks5://",
            bridge_unavailable: "Видео скачивается через браузер, а он закрыт или в нём выключено расширение pastegrab. Откройте браузер и нажмите «Повторить». Чтобы скачивать без браузера, выберите в «Настройках» «Через браузер: никогда»",
            not_started: "Эта трансляция или премьера ещё не началась. Нажмите «Повторить» после старта",
            unsupported: "На этой странице нет видео или сайт пока не поддерживается. Скопируйте прямую ссылку на ролик",
            expired: "Временная ссылка на видеофайл устарела во время загрузки. Нажмите «Повторить», чтобы получить новую",
            network: "Соединение оборвалось или сайт недоступен с текущего подключения. Проверьте интернет. Если сайт заблокирован провайдером, откройте браузер с расширением pastegrab, включите в нём VPN и нажмите «Повторить»",
            disk_full: "На диске не хватило места для загрузки и сборки файла. Освободите место или выберите другую папку кнопкой «Изменить»",
            tool_broken: "Встроенный компонент загрузчика не смог запуститься. Скачайте установщик и установите pastegrab заново",
            no_format: "У видео нет дорожек, подходящих под выбранный формат (например, нет звука для профиля «Только звук»). Выберите другой формат и повторите",
            internal: "Неизвестная ошибка. Попробуйте нажать «Повторить», а если не поможет, скопируйте отчёт ниже и отправьте разработчику",
        },
        available_in: |countries| format!("По данным сайта, видео доступно в странах: {countries}"),
        details_heading: "Подробности для разработчика (пароли и куки скрыты):",
        retry: "Повторить",
        settings: "Настройки",
        via_browser: "Скачать через браузер",
        copy_report: "Скопировать отчёт",
        copied: "Отчёт скопирован в буфер обмена",
        close: "Закрыть",
    },
    fragment: Fragment {
        label: "Фрагмент:",
        from: "с",
        to: "по",
        hint: "0:00",
        whole: "Всё видео",
        range_len: |len| format!("отрезок {len}"),
        invalid: "Время «по» должно быть больше «с»",
    },
    banner: Banner {
        update_ready: |v| format!("Доступно обновление pastegrab {v}"),
        update_now: "Обновить сейчас",
        later: "Позже",
        just_updated: |v| format!("pastegrab обновлён до версии {v}"),
        whats_new: "Что нового",
        dismiss: "Скрыть",
        whats_new_title: |v| format!("Что нового в pastegrab {v}"),
        whats_new_body: "- Если сайт не пускает программу, pastegrab скачивает видео через браузер, с его VPN и входом в аккаунт\n\
                         - «Меню» → «Расширение для браузера» сохраняет расширение в «Загрузки» и показывает, как добавить его в браузер\n\
                         - В «Настройках» (раздел «Сеть и вход») можно выбрать, когда скачивать через браузер: когда сайт не пускает, всегда или никогда\n\
                         - В окне «Почему не скачалось» появилась кнопка «Скачать через браузер»",
        version_badge: |v| format!("v{v}"),
        version_badge_outdated: |v| format!("v{v} (устарела)"),
    },
    no_plan: NoPlan {
        no_usable_format: "У видео нет форматов, которые можно скачать",
        no_video: "Здесь только звук, без видео",
        no_audio: "В этом видео нет звука",
    },
    size,
    exact_size,
    speed,
    duration,
    more: |n| format!("и ещё {n}"),
    window_title: "pastegrab",
    cannot_start: "pastegrab не запускается. Скачайте установщик и установите программу заново",
    notices: Notices {
        done: "Видео скачано",
        failed: "Видео не скачалось",
        update_title: "Доступно обновление pastegrab",
        update_body: |v| format!("Вышла версия {v}. Нажмите, чтобы открыть обновления"),
    },
    setup: Setup {
        title: "Установка pastegrab",
        ask: "Установить pastegrab?",
        where_to: |size, folder| format!("Программа займёт {size} в папке\n{folder}"),
        install: "Установить",
        installing: "Устанавливаю pastegrab",
        unpacking: "Распаковываю файлы программы",
        done: "pastegrab установлен",
        done_where: |folder| {
            format!(
                "Значок pastegrab появился на рабочем столе и в списке приложений\n\
                 Папка программы: {folder}"
            )
        },
        open: "Открыть pastegrab",
        shortcut: "Скачивание видео по ссылке",
        failed: "Не удалось установить pastegrab",
        failed_advice: "Если pastegrab открыт, закройте его и запустите установку снова",
        needs_64_bit: "pastegrab работает только на 64-разрядной Windows 8 или новее, \
                       а эта Windows 32-разрядная",
        needs_windows_8: "pastegrab работает на Windows 8 или новее",
        empty: "В этой сборке установщика нет файлов программы",
        runtime: "Устанавливаю компоненты Windows",
        checking: "Проверяю, что всё работает",
        done_broken: "pastegrab установлен, но часть программы не работает",
        details: "Подробнее о компьютере",
        report: Report {
            windows: |name, build| format!("Windows {name}, сборка {build}"),
            cpu: |name, threads, features| {
                if features.is_empty() {
                    format!("Процессор: {name}, потоков: {threads}")
                } else {
                    format!("Процессор: {name}, потоков: {threads}, {features}")
                }
            },
            memory: |mib| format!("Память: {}", gib(mib)),
            disk: |mib, hdd| match hdd {
                Some(true) => format!("Свободно на диске: {}, жёсткий диск", gib(mib)),
                Some(false) => format!("Свободно на диске: {}, SSD", gib(mib)),
                None => format!("Свободно на диске: {}", gib(mib)),
            },
            screen: |width, height| format!("Экран: {width}×{height}"),
            works: |tool, tenths| format!("{tool}: работает, {}", seconds(tenths)),
            encode: |tenths| format!("Кодирование секунды видео: {}", seconds(tenths)),
            broken: |tool, reason| format!("{tool}: не работает ({reason})"),
            tuning: |downloads, preset| {
                format!("Загрузок одновременно: {downloads}, кодирование x264: {preset}")
            },
            no_ucrt: "Компонентов Windows для Python нет: их установка не удалась или была отменена",
        },
    },
    uninstall: Uninstall {
        title: "Удаление pastegrab",
        ask: "Удалить pastegrab?\n\nПрограмма, её настройки и значки будут удалены. \
              Скачанные видео останутся на месте",
        close_first: "Сначала закройте окно pastegrab, потом удалите программу ещё раз",
        done: "pastegrab удалён. Скачанные видео остались на месте",
        failed: "Не получилось удалить pastegrab полностью",
    },
    tutorial: Tutorial {
        step: |n, total| format!("Шаг {n} из {total}"),
        steps: [
            "Скопируйте ссылку в браузере. Когда вернётесь в pastegrab, он подхватит её сам",
            "Или вставьте ссылку в это поле и нажмите «OK». Вставка работает в любом месте окна",
            "Выберите формат и нажмите «Скачать». Если нужен только кусок видео, задайте время «с» и «по»",
            "Здесь идут загрузки. Когда всё скачается, появятся «Открыть» и «Папка», а при ошибке «Повторить» и «Почему?»",
            "Видео сохраняются в папку внизу. Сменить её можно кнопкой «Изменить», а открыть подсказки ещё раз через «?»",
        ],
        back: "Назад",
        next: "Дальше",
        done: "Готово",
        skip: "Пропустить",
    },
    tray: Tray {
        open: "Открыть",
        exit: "Выход",
        close_busy: "Идёт загрузка. Прервать её и закрыть pastegrab?",
    },
    settings: SettingsDialog {
        title: "Настройки",
        tabs: ["Основные", "Сеть и вход", "Обновления"],
        clipboard: "Подхватывать ссылку из буфера",
        close_to_tray: "Сворачивать в трей при закрытии",
        telemetry: "Отправлять анонимные данные о ПК (ОС, CPU, GPU)",
        quality: "Качество видео:",
        qualities: ["Авто (по экрану)", "480p", "720p", "1080p", "Максимум"],
        downloads: "Загрузок одновременно:",
        network_heading: "Сеть и вход",
        proxy_mode: "Прокси:",
        proxy_modes: [
            "Как в Windows (VPN и прокси)",
            "Прямое подключение",
            "Свой прокси",
        ],
        proxy_address: "Адрес прокси:",
        proxy_hint: "http://127.0.0.1:8080 или socks5://127.0.0.1:10808",
        proxy_system_active: |addr| format!("Системный прокси Windows: {addr}"),
        proxy_system_none: "Системный прокси Windows не задан (обычная сеть или VPN)",
        proxy_direct_note: "Системный прокси Windows не используется",
        proxy_socks_note: "Для потоков HLS и фрагментов лучше указывать http://, а не socks5://",
        proxy_http_note: "Работает для видео, потоков HLS, фрагментов и обновлений",
        proxy_invalid: "Неверный адрес прокси. Пример: http://127.0.0.1:8080",
        browser: "Вход из браузера:",
        browser_none: "Не использовать",
        browser_auto: "Авто (браузер по умолчанию)",
        browser_auto_named: |name| format!("Авто ({name})"),
        browser_default_tag: |name| format!("{name} (по умолчанию)"),
        browser_none_found: "Поддерживаемые браузеры на этом компьютере не найдены",
        browser_note: "Помогает, если сайт просит аккаунт или проверку «я не робот»",
        bridge_mode: "Через браузер:",
        bridge_modes: ["Когда сайт не пускает", "Всегда", "Никогда"],
        bridge_connected: |names| format!("На связи: {names}"),
        bridge_disconnected: "Браузер с расширением pastegrab не открыт",
        bridge_note: "Браузер скачивает со своим VPN и входом в аккаунт",
        bridge_extension: "Сохранить расширение в «Загрузки»",
        updates_heading: "Обновления",
        auto_update: "Проверять обновления автоматически",
        update_notifications: "Уведомлять о новых версиях (звук и уведомление)",
        version: |v| format!("Версия: {v}"),
        version_outdated: |v| format!("Версия: {v} (устарела)"),
        last_checked: |when| format!("Последняя проверка: {when}"),
        last_downloaded: |when| format!("Последнее обновление: {when}"),
        never: "ещё не проверялось",
        unknown: "неизвестно",
        checking: "Проверяю обновления",
        up_to_date: "Установлена последняя версия",
        ready: |v| format!("Обновление {v} готово к установке"),
        failed: "Не удалось проверить обновления",
        not_installed: "Обновления работают только в установленной версии",
        check_now: "Проверить обновления",
        restart_update: "Обновить и перезапустить",
        restart_busy: "Идёт загрузка. Прервать её и перезапустить pastegrab?",
        save: "Сохранить",
        cancel: "Отмена",
    },
};

/// Binary gigabytes from MiB: whole from 10 up, with a tenth below.
fn gib(mib: u64) -> String {
    let tenths = mib.saturating_mul(10).saturating_add(512) / 1024;
    if tenths >= 100 || tenths.is_multiple_of(10) {
        format!("{} ГБ", (tenths + 5) / 10)
    } else {
        format!("{},{} ГБ", tenths / 10, tenths % 10)
    }
}

fn seconds(tenths: u64) -> String {
    format!("{},{} с", tenths / 10, tenths % 10)
}

fn size(bytes: u64) -> String {
    format!("около {}", exact_size(bytes))
}

fn exact_size(bytes: u64) -> String {
    if bytes >= GB {
        let tenths = bytes.saturating_add(GB / 20) / (GB / 10);
        format!("{},{} ГБ", tenths / 10, tenths % 10)
    } else if bytes >= MB {
        format!("{} МБ", bytes.saturating_add(MB / 2) / MB)
    } else {
        format!("{} КБ", (bytes.saturating_add(KB / 2) / KB).max(1))
    }
}

fn speed(per_second: u64) -> String {
    if per_second >= MB {
        let tenths = per_second / (MB / 10);
        format!("{},{} МБ/с", tenths / 10, tenths % 10)
    } else {
        format!("{} КБ/с", per_second / KB)
    }
}

fn duration(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::{RU, duration, exact_size, size, speed};

    #[test]
    fn numbers_read_the_russian_way() {
        assert_eq!(size(1_830_000_000), "около 1,8 ГБ");
        assert_eq!(exact_size(1_830_000_000), "1,8 ГБ");
        assert_eq!(size(631_667), "около 632 КБ");
        assert_eq!(size(20), "около 1 КБ");
        assert_eq!(size(640_400_000), "около 640 МБ");
        assert_eq!(speed(2_150_000), "2,1 МБ/с");
        assert_eq!(speed(640_000), "640 КБ/с");
        assert_eq!(duration(19), "0:19");
        assert_eq!(duration(9664), "2:41:04");
    }

    #[test]
    fn ui_text_has_no_trailing_dots_or_hardcoded_paste_shortcut() {
        let mut texts: Vec<String> = vec![
            RU.paste_hint.into(),
            RU.extension.steps.into(),
            RU.ready_hint.into(),
            RU.cannot_start.into(),
            RU.banner.whats_new_body.into(),
            (RU.notices.update_body)("0.5.1"),
            (RU.setup.done_where)("C:\\pg"),
            RU.setup.failed_advice.into(),
            RU.setup.needs_64_bit.into(),
            RU.setup.needs_windows_8.into(),
            RU.setup.empty.into(),
            RU.uninstall.ask.into(),
            RU.uninstall.close_first.into(),
            RU.uninstall.done.into(),
            RU.uninstall.failed.into(),
            RU.settings.proxy_invalid.into(),
        ];
        texts.extend(RU.tutorial.steps.iter().map(|&s| s.to_owned()));
        let advice = &RU.failure_dialog.advice;
        texts.extend(
            [
                advice.engine_outdated,
                advice.bot_wall,
                advice.bot_check,
                advice.needs_login,
                advice.unavailable,
                advice.geo_blocked,
                advice.drm_protected,
                advice.proxy_error,
                advice.bridge_unavailable,
                advice.not_started,
                advice.unsupported,
                advice.expired,
                advice.network,
                advice.disk_full,
                advice.tool_broken,
                advice.no_format,
                advice.internal,
            ]
            .into_iter()
            .map(str::to_owned),
        );
        for text in texts {
            assert!(!text.contains("Ctrl+V"), "hardcoded shortcut in: {text}");
            for line in text.lines() {
                assert!(!line.trim_end().ends_with('.'), "trailing dot in: {line}");
            }
        }
    }
}
