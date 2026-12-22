//! All texts of the program in every supported language.
//!
//! Measurement code never contains texts: it reports enums, which are turned
//! into words here. `{}` marks a value, see `fill`.

use crate::drive::Problem;
use crate::ext_bench::Phase;
use crate::sysinfo::{Disk, SysInfo};
use crate::util::{from_wide, wide};
use std::ptr::null_mut;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    De,
    It,
    Fr,
    Es,
    Pl,
    Ru,
}

impl Lang {
    pub const ALL: [Lang; 7] = [Lang::En, Lang::De, Lang::It, Lang::Fr, Lang::Es, Lang::Pl, Lang::Ru];

    /// ISO 639-1 code, also used in the settings.
    pub fn code(self) -> &'static str {
        ["en", "de", "it", "fr", "es", "pl", "ru"][self as usize]
    }

    /// Name in the language itself.
    pub fn name(self) -> &'static str {
        ["English", "Deutsch", "Italiano", "Français", "Español", "Polski", "Русский"][self as usize]
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }

    /// From a Windows language identifier; English if it is not supported.
    fn from_langid(id: u16) -> Lang {
        match id & 0x3FF {
            0x07 => Lang::De,
            0x10 => Lang::It,
            0x0C => Lang::Fr,
            0x0A => Lang::Es,
            0x15 => Lang::Pl,
            0x19 => Lang::Ru,
            _ => Lang::En,
        }
    }

    /// The display language of Windows.
    pub fn system() -> Lang {
        // SAFETY: no preconditions.
        Lang::from_langid(unsafe { GetUserDefaultUILanguage() })
    }

    pub fn texts(self) -> &'static Texts {
        &TEXTS[self as usize]
    }
}

pub const SETTINGS: &str = r"Software\WinSpeedSYS";

/// The language picked in an earlier run; `None` to follow Windows.
pub fn saved_choice(settings: &str) -> Option<Lang> {
    let mut buf = [0u16; 8];
    let mut size = size_of_val(&buf) as u32;
    let (key, value) = (wide(settings), wide("Language"));
    // SAFETY: `size` is the size of `buf`; RegGetValueW terminates strings.
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut size)
    };
    if status == 0 { Lang::from_code(&from_wide(&buf)) } else { None }
}

pub fn save_choice(settings: &str, choice: Option<Lang>) {
    let (key, value, data) = (wide(settings), wide("Language"), wide(choice.map_or("auto", Lang::code)));
    // SAFETY: NUL-terminated strings; the size is in bytes. Failing only means
    // the choice is not remembered.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_SZ, data.as_ptr().cast(), data.len() as u32 * 2) };
}

/// Defines `Texts` and one table per language, so a missing translation does
/// not compile. Order: en, de, it, fr, es, pl, ru.
macro_rules! texts {
    ($($key:ident: $en:literal, $de:literal, $it:literal, $fr:literal, $es:literal, $pl:literal, $ru:literal;)*) => {
        pub struct Texts {
            pub lang: Lang,
            $(pub $key: &'static str,)*
        }

        static TEXTS: [Texts; 7] = [
            Texts { lang: Lang::En, $($key: $en,)* },
            Texts { lang: Lang::De, $($key: $de,)* },
            Texts { lang: Lang::It, $($key: $it,)* },
            Texts { lang: Lang::Fr, $($key: $fr,)* },
            Texts { lang: Lang::Es, $($key: $es,)* },
            Texts { lang: Lang::Pl, $($key: $pl,)* },
            Texts { lang: Lang::Ru, $($key: $ru,)* },
        ];

        impl Texts {
            /// Every key with its text.
            pub fn all(&self) -> Vec<(&'static str, &'static str)> {
                vec![$((stringify!($key), self.$key),)*]
            }
        }
    };
}

#[rustfmt::skip]
texts! {
    // Function-key bar.
    key_quick: "Quick test", "Schnelltest", "Test rapido", "Test rapide", "Test rápido", "Szybki test", "Быстрый тест";
    key_stop: "Stop", "Stopp", "Stop", "Arrêt", "Parar", "Stop", "Стоп";
    key_disk: "Disk", "Platte", "Disco", "Disque", "Disco", "Dysk", "Диск";
    key_report: "Report", "Bericht", "Rapporto", "Rapport", "Informe", "Raport", "Отчёт";
    key_extended: "Extended test", "Erweiterter Test", "Test esteso", "Test étendu", "Test ampliado", "Test rozszerzony", "Полный тест";
    key_view: "View", "Ansicht", "Vista", "Vue", "Vista", "Widok", "Вид";
    key_language: "Language", "Sprache", "Lingua", "Langue", "Idioma", "Język", "Язык";
    key_exit: "Exit", "Ende", "Esci", "Quitter", "Salir", "Wyjście", "Выход";

    // Status line.
    ready: "Ready. F2 = quick test, F6 = extended test.", "Bereit. F2 = Schnelltest, F6 = erweiterter Test.", "Pronto. F2 = test rapido, F6 = test esteso.", "Prêt. F2 = test rapide, F6 = test étendu.", "Listo. F2 = test rápido, F6 = test ampliado.", "Gotowy. F2 = szybki test, F6 = test rozszerzony.", "Готово. F2 = быстрый тест, F6 = полный тест.";
    ready_no_access: "Ready. No raw disk access - run as Administrator.", "Bereit. Kein Plattenzugriff - als Administrator starten.", "Pronto. Nessun accesso ai dischi - avvia come admin.", "Prêt. Pas d'accès disque - lancer en administrateur.", "Listo. Sin acceso al disco - ejecutar como admin.", "Gotowy. Brak dostępu do dysku - uruchom jako admin.", "Готово. Нет доступа к диску - запустите как админ.";
    disk_to_test: "Disk to test: {}, {}", "Zu testende Platte: {}, {}", "Disco da testare: {}, {}", "Disque à tester : {}, {}", "Disco a probar: {}, {}", "Dysk do testu: {}, {}", "Диск для теста: {}, {}";
    running_cpu: "Running CPU benchmark...", "CPU-Test läuft...", "Test della CPU in corso...", "Test du processeur en cours...", "Probando la CPU...", "Trwa test procesora...", "Идёт тест процессора...";
    running_mem: "Running memory test...", "Speichertest läuft...", "Test della memoria in corso...", "Test de la mémoire en cours...", "Probando la memoria...", "Trwa test pamięci...", "Идёт тест памяти...";
    running_disk: "Running disk test...", "Plattentest läuft...", "Test del disco in corso...", "Test du disque en cours...", "Probando el disco...", "Trwa test dysku...", "Идёт тест диска...";
    running_extended: "Running extended test...", "Erweiterter Test läuft...", "Test esteso in corso...", "Test étendu en cours...", "Test ampliado en curso...", "Trwa test rozszerzony...", "Идёт полный тест...";
    stopping: "Stopping...", "Wird gestoppt...", "Arresto in corso...", "Arrêt en cours...", "Deteniendo...", "Zatrzymywanie...", "Остановка...";
    stopped: "Test stopped.", "Test gestoppt.", "Test interrotto.", "Test arrêté.", "Test detenido.", "Test zatrzymany.", "Тест остановлен.";
    finished: "All tests finished. Press F5 to save a report.", "Alle Tests fertig. F5 speichert einen Bericht.", "Test completati. Premi F5 per salvare un rapporto.", "Tests terminés. F5 enregistre un rapport.", "Tests terminados. F5 guarda un informe.", "Testy zakończone. F5 zapisuje raport.", "Тесты завершены. F5 сохраняет отчёт.";
    finished_no_disk: "Tests finished; disk test unavailable.", "Tests fertig; Plattentest nicht verfügbar.", "Test completati; test del disco non disponibile.", "Tests terminés ; test du disque indisponible.", "Tests terminados; test de disco no disponible.", "Testy zakończone; test dysku niedostępny.", "Тесты завершены; тест диска недоступен.";
    saved: "Report saved: {}", "Bericht gespeichert: {}", "Rapporto salvato: {}", "Rapport enregistré : {}", "Informe guardado: {}", "Zapisano raport: {}", "Отчёт сохранён: {}";
    save_failed: "Failed to save report: {}", "Speichern fehlgeschlagen: {}", "Salvataggio non riuscito: {}", "Échec de l'enregistrement : {}", "Error al guardar: {}", "Nie udało się zapisać: {}", "Не удалось сохранить: {}";

    // Steps of the extended test.
    phase_latency: "Memory access time, block {}", "Speicherzugriffszeit, Block {}", "Tempo di accesso alla memoria, blocco {}", "Temps d'accès mémoire, bloc {}", "Tiempo de acceso a memoria, bloque {}", "Czas dostępu do pamięci, blok {}", "Время доступа к памяти, блок {}";
    phase_pattern: "Memory pattern test: {}", "Speichermustertest: {}", "Test dei pattern di memoria: {}", "Test des motifs mémoire : {}", "Test de patrones de memoria: {}", "Test wzorców pamięci: {}", "Тест памяти шаблонами: {}";
    phase_sequential: "Disk: sequential read, {} KB blocks", "Platte: sequenziell lesen, {}-KB-Blöcke", "Disco: lettura sequenziale, blocchi da {} KB", "Disque : lecture séquentielle, blocs de {} KB", "Disco: lectura secuencial, bloques de {} KB", "Dysk: odczyt sekwencyjny, bloki {} KB", "Диск: последовательное чтение, блоки {} KB";
    phase_access: "Disk: access time", "Platte: Zugriffszeit", "Disco: tempo di accesso", "Disque : temps d'accès", "Disco: tiempo de acceso", "Dysk: czas dostępu", "Диск: время доступа";
    phase_queue: "Disk: random 4 KB reads, queue depth 32", "Platte: zufällig 4 KB lesen, Warteschlange 32", "Disco: letture casuali 4 KB, coda 32", "Disque : lectures aléatoires 4 KB, file 32", "Disco: lecturas aleatorias 4 KB, cola 32", "Dysk: losowe odczyty 4 KB, kolejka 32", "Диск: случайное чтение 4 KB, очередь 32";

    // Problems.
    drive_not_ready: "Drive not ready", "Laufwerk nicht bereit", "Unità non pronta", "Lecteur non prêt", "Unidad no preparada", "Dysk niegotowy", "Диск не готов";
    no_access: "No raw disk access. Relaunch as Administrator.", "Kein Plattenzugriff. Als Administrator neu starten.", "Nessun accesso ai dischi. Riavvia come amministratore.", "Pas d'accès au disque. Relancer en administrateur.", "Sin acceso al disco. Reiniciar como administrador.", "Brak dostępu do dysku. Uruchom jako administrator.", "Нет доступа к диску. Запустите как администратор.";
    problem_open: "Cannot open the drive (needs Administrator).", "Laufwerk lässt sich nicht öffnen (Administrator nötig).", "Impossibile aprire l'unità (serve l'amministratore).", "Impossible d'ouvrir le lecteur (administrateur requis).", "No se puede abrir la unidad (requiere administrador).", "Nie można otworzyć dysku (wymaga administratora).", "Не удаётся открыть диск (нужен администратор).";
    problem_geometry: "Cannot read the drive size (no media?).", "Laufwerksgröße nicht lesbar (kein Medium?).", "Dimensione dell'unità non leggibile (nessun supporto?).", "Taille du lecteur illisible (pas de support ?).", "No se puede leer el tamaño (¿sin medio?).", "Nie można odczytać rozmiaru dysku (brak nośnika?).", "Не удаётся узнать размер диска (нет носителя?).";
    problem_small: "The drive is too small to test.", "Das Laufwerk ist zu klein für den Test.", "L'unità è troppo piccola per il test.", "Le lecteur est trop petit pour le test.", "La unidad es demasiado pequeña para el test.", "Dysk jest za mały do testu.", "Диск слишком мал для теста.";
    problem_read: "The drive returned read errors.", "Das Laufwerk meldet Lesefehler.", "L'unità ha restituito errori di lettura.", "Le lecteur a renvoyé des erreurs de lecture.", "La unidad devolvió errores de lectura.", "Dysk zgłosił błędy odczytu.", "Диск сообщил об ошибках чтения.";

    // Live panels.
    cpu_load: "cpu load", "CPU-Last", "carico cpu", "charge cpu", "carga de cpu", "obciążenie cpu", "загрузка cpu";
    cores: "cores", "Kerne", "core", "cœurs", "núcleos", "rdzenie", "ядра";
    up: "up", "läuft seit", "attivo da", "actif depuis", "activo desde hace", "działa od", "работает";
    day: "d", "T", "g", "j", "d", "d", "д";
    mem: "mem", "RAM", "mem", "mém", "mem", "pamięć", "память";
    used: "Used", "Belegt", "In uso", "Utilisé", "En uso", "Zajęte", "Занято";
    available: "Available", "Verfügbar", "Disponibile", "Disponible", "Disponible", "Dostępne", "Доступно";
    commit: "Commit", "Zugesichert", "Allocata", "Allouée", "Asignada", "Przydzielone", "Выделено";
    free: "Free", "Frei", "Libero", "Libre", "Libre", "Wolne", "Своб.";
    disks: "disks", "Laufwerke", "dischi", "disques", "discos", "dyski", "диски";

    // System info.
    system_info: "system info", "Systeminfo", "informazioni di sistema", "informations système", "información del sistema", "informacje o systemie", "сведения о системе";
    processor: "Processor", "Prozessor", "Processore", "Processeur", "Procesador", "Procesor", "Процессор";
    cores_threads: "{} MHz, {} cores / {} threads", "{} MHz, {} Kerne / {} Threads", "{} MHz, {} core / {} thread", "{} MHz, {} cœurs / {} threads", "{} MHz, {} núcleos / {} hilos", "{} MHz, rdzenie: {}, wątki: {}", "{} MHz, ядер: {}, потоков: {}";
    cache: "Cache", "Cache", "Cache", "Cache", "Caché", "Pamięć podręczna", "Кэш";
    memory_size: "Memory size", "Speichergröße", "Memoria", "Mémoire", "Memoria", "Pamięć", "Память";
    memory_total_free: "{} MB total, {} MB free", "{} MB gesamt, {} MB frei", "{} MB totali, {} MB liberi", "{} MB au total, {} MB libres", "{} MB en total, {} MB libres", "{} MB razem, {} MB wolne", "{} MB всего, {} MB свободно";
    memory_bandwidth: "Memory bandwidth", "Speicherdurchsatz", "Banda memoria", "Débit mémoire", "Ancho de banda", "Przepustowość", "Скорость памяти";
    probe: "{} MB/s (probe)", "{} MB/s (Stichprobe)", "{} MB/s (stima)", "{} MB/s (estimation)", "{} MB/s (estimación)", "{} MB/s (szacunek)", "{} MB/s (оценка)";
    page_file: "Commit limit", "Zusicherungslimit", "Limite allocabile", "Limite allouable", "Límite asignable", "Limit przydziału", "Предел выделения";
    gpu: "GPU", "Grafikkarte", "Scheda grafica", "Carte graphique", "Gráfica", "Karta graficzna", "Видеокарта";
    gpu_memory: "GPU memory", "Grafikspeicher", "Memoria grafica", "Mémoire vidéo", "Memoria gráfica", "Pamięć karty", "Видеопамять";
    display_mode: "Display mode", "Bildschirmmodus", "Modalità schermo", "Mode d'affichage", "Modo de pantalla", "Tryb ekranu", "Режим экрана";
    hard_disk: "Hard disk {}", "Festplatte {}", "Disco fisso {}", "Disque dur {}", "Disco duro {}", "Dysk {}", "Диск {}";
    none_detected: "none detected", "nicht vorhanden", "nessuno", "aucun", "ninguno", "nie wykryto", "не обнаружен";
    no_media: "(no media / no label)", "(kein Medium / Name)", "(nessun supporto / nome)", "(pas de support / nom)", "(sin medio / nombre)", "(brak nośnika / nazwy)", "(нет носителя / метки)";
    unknown_disk: "Unknown disk", "Unbekannte Platte", "Disco sconosciuto", "Disque inconnu", "Disco desconocido", "Nieznany dysk", "Неизвестный диск";
    unknown: "Unknown", "Unbekannt", "Sconosciuto", "Inconnu", "Desconocido", "Nieznany", "Неизвестно";
    system: "System", "System", "Sistema", "Système", "Sistema", "System", "Система";
    os: "OS", "Betriebssystem", "Sistema operativo", "OS", "Sistema operativo", "System operacyjny", "ОС";
    machine: "Machine", "Rechner", "Computer", "Machine", "Equipo", "Komputer", "Компьютер";

    // Quick test panels.
    processor_benchmark: "processor benchmark", "Prozessortest", "test del processore", "test du processeur", "test del procesador", "test procesora", "тест процессора";
    this_pc: "THIS PC", "DIESER PC", "QUESTO PC", "CE PC", "ESTE PC", "TEN PC", "ЭТОТ ПК";
    this_disk: "THIS DISK", "DIESE PLATTE", "QUESTO DISCO", "CE DISQUE", "ESTE DISCO", "TEN DYSK", "ЭТОТ ДИСК";
    testing: "TESTING...", "TEST LÄUFT...", "IN CORSO...", "EN COURS...", "EN CURSO...", "TRWA TEST...", "ИДЁТ ТЕСТ...";
    press: "PRESS {}", "{} DRÜCKEN", "PREMI {}", "APPUYER {}", "PULSE {}", "NACIŚNIJ {}", "НАЖМИТЕ {}";
    drive_speed: "drive speed, MB/s", "Laufwerkstempo, MB/s", "velocità dischi, MB/s", "vitesse des disques, MB/s", "velocidad de discos, MB/s", "prędkość dysków, MB/s", "скорость дисков, MB/s";
    disk_sweep: "disk sweep, MB/s", "Plattendurchlauf, MB/s", "scansione del disco, MB/s", "balayage du disque, MB/s", "barrido del disco, MB/s", "przebieg dysku, MB/s", "проход по диску, MB/s";
    average_seek: "Average seek", "Mittl. Suchzeit", "Ricerca media", "Accès moyen", "Búsqueda media", "Średni dostęp", "Средний поиск";
    track_to_track: "Track-to-track", "Spur zu Spur", "Traccia-traccia", "Piste à piste", "Pista a pista", "Ścieżka-ścieżka", "Соседние дор.";
    random_access: "Random access", "Zufallszugriff", "Accesso casuale", "Accès aléatoire", "Acceso aleatorio", "Dostęp losowy", "Случ. доступ";
    linear_read: "Linear read", "Linear lesen", "Lettura lineare", "Lecture linéaire", "Lectura lineal", "Odczyt liniowy", "Линейное чтение";
    linear_verify: "Linear verify", "Linear prüfen", "Verifica lineare", "Vérif. linéaire", "Verif. lineal", "Weryf. liniowa", "Линейн. проверка";
    buffered_read: "Buffered read", "Gepuffert lesen", "Lettura buffer", "Lecture tampon", "Lectura en búfer", "Odczyt buforow.", "Буфер. чтение";
    random_read: "Random read", "Zufällig lesen", "Lettura casuale", "Lect. aléatoire", "Lect. aleatoria", "Odczyt losowy", "Случ. чтение";
    sweep_complete: "Sweep complete", "Durchlauf fertig", "Scansione completata", "Balayage terminé", "Barrido completo", "Przebieg zakończony", "Проход завершён";
    testing_track: "Testing track {} from {}", "Teste Spur {} von {}", "Test traccia {} di {}", "Test piste {} sur {}", "Probando pista {} de {}", "Test ścieżki {} z {}", "Дорожка {} из {}";
    memory_test: "memory test, MB/s", "Speichertest, MB/s", "test della memoria, MB/s", "test de la mémoire, MB/s", "test de memoria, MB/s", "test pamięci, MB/s", "тест памяти, MB/s";
    testing_memory: "Testing extended memory...", "Teste Arbeitsspeicher...", "Test memoria estesa...", "Test mémoire étendue...", "Probando la memoria...", "Test pamięci...", "Проверка памяти...";
    passed: "PASSED", "BESTANDEN", "SUPERATO", "RÉUSSI", "SUPERADO", "ZALICZONY", "ПРОЙДЕН";
    failed: "FAILED", "FEHLER", "FALLITO", "ÉCHEC", "FALLIDO", "BŁĄD", "ОШИБКА";
    read_at: "Read at {}", "Lesen bei {}", "Lettura {}", "Lecture {}", "Lectura {}", "Odczyt {}", "Чтение {}";
    peak_read: "Peak reading", "Max. Lesen", "Max lettura", "Lecture max", "Lectura máx.", "Maks. odczyt", "Макс. чтение";
    peak_write: "Peak writing", "Max. Schreiben", "Max scrittura", "Écriture max", "Escritura máx.", "Maks. zapis", "Макс. запись";
    peak_copy: "Peak moving", "Max. Kopieren", "Max copia", "Copie max", "Copia máx.", "Maks. kopiowanie", "Макс. копир.";
    read: "Read", "Lesen", "Lettura", "Lecture", "Lectura", "Odczyt", "Чтение";
    write: "Write", "Schreiben", "Scrittura", "Écriture", "Escritura", "Zapis", "Запись";
    copy: "Copy", "Kopieren", "Copia", "Copie", "Copia", "Kopiowanie", "Копирование";

    // Extended test panels.
    extended_cpu: "cpu: single core / all cores", "CPU: ein Kern / alle Kerne", "cpu: un core / tutti i core", "cpu : un cœur / tous les cœurs", "cpu: un núcleo / todos", "cpu: jeden rdzeń / wszystkie", "cpu: одно ядро / все ядра";
    one_core: "1 core", "1 Kern", "1 core", "1 cœur", "1 núcleo", "1 rdzeń", "1 ядро";
    all_cores: "all cores", "alle Kerne", "tutti i core", "tous", "todos", "wszystkie", "все ядра";
    threads: "{} threads", "{} Threads", "{} thread", "{} threads", "{} hilos", "wątki: {}", "потоки: {}";
    scaling: "scaling", "Skalierung", "scalabilità", "accélération", "escalado", "skalowanie", "ускорение";
    pi: "Pi, 1000 digits", "Pi, 1000 Stellen", "Pi, 1000 cifre", "Pi, 1000 décimales", "Pi, 1000 cifras", "Pi, 1000 cyfr", "Pi, 1000 цифр";
    primes: "Prime numbers", "Primzahlen", "Numeri primi", "Nombres premiers", "Números primos", "Liczby pierwsze", "Простые числа";
    sorting: "Sorting", "Sortieren", "Ordinamento", "Tri", "Ordenación", "Sortowanie", "Сортировка";
    ram_read: "RAM read", "RAM lesen", "Lettura RAM", "Lecture RAM", "Lectura RAM", "Odczyt RAM", "Чтение RAM";
    ram_write: "RAM write", "RAM schreiben", "Scrittura RAM", "Écriture RAM", "Escritura RAM", "Zapis RAM", "Запись RAM";
    error_short: "ERR", "FEHL", "ERR", "ERR", "ERR", "BŁĄD", "ОШИБ";
    computing: "Computing...", "Berechne...", "Calcolo...", "Calcul...", "Calculando...", "Obliczanie...", "Вычисление...";
    press_key: "Press {}", "{} drücken", "Premi {}", "Appuyer sur {}", "Pulse {}", "Naciśnij {}", "Нажмите {}";
    score: "score, 1000 = one i7-9700 core", "Punkte, 1000 = ein i7-9700-Kern", "punti, 1000 = un core i7-9700", "score, 1000 = un cœur i7-9700", "puntos, 1000 = núcleo i7-9700", "wynik, 1000 = rdzeń i7-9700", "баллы, 1000 = ядро i7-9700";
    single: "SINGLE", "EIN KERN", "UN CORE", "UN CŒUR", "UN NÚCLEO", "JEDEN RDZEŃ", "ОДНО ЯДРО";
    multi: "MULTI", "ALLE KERNE", "TUTTI", "TOUS", "TODOS", "WSZYSTKIE", "ВСЕ ЯДРА";
    all_vs_one: "All cores vs one", "Alle Kerne zu einem", "Tutti i core / uno", "Tous les cœurs / un", "Todos los núcleos / uno", "Wszystkie rdzenie / jeden", "Все ядра / одно";
    efficiency: "Per-thread efficiency", "Effizienz pro Thread", "Efficienza per thread", "Efficacité par thread", "Eficiencia por hilo", "Wydajność na wątek", "Эффективность потока";
    verified: "Results verified", "Ergebnisse geprüft", "Risultati verificati", "Résultats vérifiés", "Resultados verificados", "Sprawdzone wyniki", "Проверено результатов";
    of: "{} of {}", "{} von {}", "{} di {}", "{} sur {}", "{} de {}", "{} z {}", "{} из {}";
    latency: "memory access time, ns", "Speicherzugriffszeit, ns", "tempo di accesso memoria, ns", "temps d'accès mémoire, ns", "tiempo de acceso a memoria, ns", "czas dostępu do pamięci, ns", "время доступа к памяти, ns";
    latency_hint: "Random reads by block size", "Zufälliges Lesen nach Blockgröße", "Letture casuali per blocco", "Lectures aléatoires par bloc", "Lecturas aleatorias por bloque", "Losowe odczyty wg rozmiaru bloku", "Случайное чтение по размеру блока";
    pattern_test: "memory pattern test", "Speichermustertest", "test pattern di memoria", "test des motifs mémoire", "test de patrones", "test wzorców pamięci", "тест памяти шаблонами";
    pattern_hint: "Write and verify, 6 patterns", "Schreiben und prüfen, 6 Muster", "Scrivi e verifica, 6 pattern", "Écrire et vérifier, 6 motifs", "Escribir y verificar, 6 patrones", "Zapis i weryfikacja, 6 wzorców", "Запись и проверка, 6 шаблонов";
    pattern_address: "address", "Adresse", "indirizzo", "adresse", "dirección", "adres", "адрес";
    pattern_random: "random", "Zufall", "casuale", "aléatoire", "aleatorio", "losowy", "случайный";
    errors: "errors: {}", "Fehler: {}", "errori: {}", "erreurs : {}", "errores: {}", "błędy: {}", "ошибок: {}";
    disk: "disk: {}", "Platte: {}", "disco: {}", "disque : {}", "disco: {}", "dysk: {}", "диск: {}";
    sequential: "Sequential read by block size, MB/s", "Sequenziell lesen nach Blockgröße, MB/s", "Lettura sequenziale per blocco, MB/s", "Lecture séquentielle par bloc, MB/s", "Lectura secuencial por bloque, MB/s", "Odczyt sekwencyjny wg bloku, MB/s", "Последовательное чтение по блокам, MB/s";
    random_4k: "Random 4K, {}", "Zufällig 4K, {}", "Casuale 4K, {}", "Aléatoire 4K, {}", "Aleatorio 4K, {}", "Losowo 4K, {}", "Случайно 4K, {}";
    access_min: "Access time, min", "Zugriffszeit, min.", "Tempo di accesso, min", "Temps d'accès, min", "Tiempo de acceso, mín.", "Czas dostępu, min.", "Время доступа, мин.";
    access_median: "Access time, median", "Zugriffszeit, Median", "Tempo di accesso, mediana", "Temps d'accès, médiane", "Tiempo de acceso, mediana", "Czas dostępu, mediana", "Время доступа, медиана";
    access_average: "Access time, average", "Zugriffszeit, Mittel", "Tempo di accesso, media", "Temps d'accès, moyenne", "Tiempo de acceso, media", "Czas dostępu, średni", "Время доступа, среднее";
    access_p99: "99% of reads below", "99% der Zugriffe unter", "99% delle letture sotto", "99% des lectures sous", "99% de lecturas bajo", "99% odczytów poniżej", "99% чтений быстрее";
    access_max: "Access time, max", "Zugriffszeit, max.", "Tempo di accesso, max", "Temps d'accès, max", "Tiempo de acceso, máx.", "Czas dostępu, maks.", "Время доступа, макс.";
    access_by_position: "Access time by position on the disk, us", "Zugriffszeit nach Position auf der Platte, us", "Tempo di accesso per posizione sul disco, us", "Temps d'accès selon la position sur le disque, us", "Tiempo de acceso por posición en el disco, us", "Czas dostępu wg położenia na dysku, us", "Время доступа по положению на диске, us";

    // Menus.
    save_report: "save report", "Bericht speichern", "salva rapporto", "enregistrer le rapport", "guardar informe", "zapisz raport", "сохранить отчёт";
    about_html: "graphical, with charts", "grafisch, mit Diagrammen", "grafico, con diagrammi", "avec graphiques", "gráfico, con diagramas", "graficzny, z wykresami", "с графиками";
    about_txt: "plain text", "reiner Text", "testo semplice", "texte brut", "texto simple", "zwykły tekst", "простой текст";
    menu_hint: "Arrows + Enter, or the red key. Esc = cancel", "Pfeile + Enter oder rote Taste. Esc = Abbruch", "Frecce + Invio o tasto rosso. Esc = annulla", "Flèches + Entrée ou touche rouge. Échap = annuler", "Flechas + Intro o tecla roja. Esc = cancelar", "Strzałki + Enter lub czerwony klawisz. Esc = anuluj", "Стрелки + Enter или красная клавиша. Esc = отмена";
    language: "language", "Sprache", "lingua", "langue", "idioma", "język", "язык";
    automatic: "Windows language", "Windows-Sprache", "Lingua di Windows", "Langue de Windows", "Idioma de Windows", "Język Windows", "Язык Windows";

    // Reports.
    report_title: "WinSpeedSYS report", "WinSpeedSYS-Bericht", "Rapporto WinSpeedSYS", "Rapport WinSpeedSYS", "Informe WinSpeedSYS", "Raport WinSpeedSYS", "Отчёт WinSpeedSYS";
    no_results: "No benchmark results: run a test before saving.", "Keine Messwerte: vor dem Speichern einen Test ausführen.", "Nessun risultato: esegui un test prima di salvare.", "Aucun résultat : lancer un test avant d'enregistrer.", "Sin resultados: ejecute un test antes de guardar.", "Brak wyników: przed zapisem uruchom test.", "Нет результатов: сначала выполните тест.";
    results: "results", "Ergebnisse", "risultati", "résultats", "resultados", "wyniki", "результаты";
    index: "Processor index", "Prozessorindex", "Indice processore", "Indice processeur", "Índice del procesador", "Indeks procesora", "Индекс процессора";
    integer: "Integer, M numbers/s", "Ganzzahl, Mio. Zahlen/s", "Interi, M numeri/s", "Entiers, M nombres/s", "Enteros, M números/s", "Całkowite, mln liczb/s", "Целые, млн чисел/с";
    float: "Floating point, GFLOPS", "Gleitkomma, GFLOPS", "Virgola mobile, GFLOPS", "Virgule flottante, GFLOPS", "Coma flotante, GFLOPS", "Zmiennoprzec., GFLOPS", "Вещественные, GFLOPS";
    memory: "Memory test", "Speichertest", "Test della memoria", "Test de la mémoire", "Test de memoria", "Test pamięci", "Тест памяти";
    block: "Block", "Block", "Blocco", "Bloc", "Bloque", "Blok", "Блок";
    tested_disk: "Tested disk", "Getestete Platte", "Disco testato", "Disque testé", "Disco probado", "Testowany dysk", "Проверенный диск";
    disk_test: "Disk test", "Plattentest", "Test del disco", "Test du disque", "Test de disco", "Test dysku", "Тест диска";
    extended_test: "Extended test", "Erweiterter Test", "Test esteso", "Test étendu", "Test ampliado", "Test rozszerzony", "Полный тест";
    incomplete: "(incomplete)", "(unvollständig)", "(incompleto)", "(incomplet)", "(incompleto)", "(niepełny)", "(неполный)";
    workload: "Workload", "Aufgabe", "Carico", "Charge", "Carga", "Zadanie", "Задача";
    unit: "Unit", "Einheit", "Unità", "Unité", "Unidad", "Jedn.", "Ед.";
    result: "Result", "Ergebnis", "Risultato", "Résultat", "Resultado", "Wynik", "Результат";
    error: "ERROR", "FEHLER", "ERRORE", "ERREUR", "ERROR", "BŁĄD", "ОШИБКА";
    data_verified: "data verified", "Daten geprüft", "dati verificati", "données vérifiées", "datos verificados", "dane zweryfikowane", "данные проверены";
    data_errors: "DATA ERRORS", "DATENFEHLER", "ERRORI NEI DATI", "ERREURS DE DONNÉES", "ERRORES DE DATOS", "BŁĘDY DANYCH", "ОШИБКИ ДАННЫХ";
    score_unit: "1000 = one core of a Core i7-9700", "1000 = ein Kern eines Core i7-9700", "1000 = un core di un Core i7-9700", "1000 = un cœur d'un Core i7-9700", "1000 = un núcleo de un Core i7-9700", "1000 = jeden rdzeń Core i7-9700", "1000 = одно ядро Core i7-9700";
    perfect_share: "Share of perfect scaling", "Anteil an idealer Skalierung", "Quota della scalabilità ideale", "Part de l'accélération idéale", "Parte del escalado ideal", "Część idealnego skalowania", "Доля идеального ускорения";
    log_scale: "Logarithmic scale; the reference values are illustrative.", "Logarithmische Skala; die Vergleichswerte sind Richtwerte.", "Scala logaritmica; i valori di riferimento sono indicativi.", "Échelle logarithmique ; les valeurs de référence sont indicatives.", "Escala logarítmica; los valores de referencia son orientativos.", "Skala logarytmiczna; wartości odniesienia są orientacyjne.", "Логарифмическая шкала; справочные значения ориентировочные.";
    top_note: "Slower reads than the scale are drawn at its top.", "Langsamere Zugriffe als die Skala stehen am oberen Rand.", "Le letture oltre la scala sono disegnate in alto.", "Les lectures hors échelle sont placées tout en haut.", "Las lecturas fuera de escala se dibujan arriba.", "Odczyty wolniejsze niż skala są rysowane u góry.", "Чтения за пределами шкалы показаны у верхнего края.";
    read_across: "Read speed across the drive, MB/s", "Lesetempo über das Laufwerk, MB/s", "Velocità di lettura lungo il disco, MB/s", "Vitesse de lecture le long du disque, MB/s", "Velocidad de lectura a lo largo del disco, MB/s", "Prędkość odczytu wzdłuż dysku, MB/s", "Скорость чтения по всему диску, MB/s";
    read_compared: "Linear read compared, MB/s", "Lineares Lesen im Vergleich, MB/s", "Lettura lineare a confronto, MB/s", "Lecture linéaire comparée, MB/s", "Lectura lineal comparada, MB/s", "Porównanie odczytu liniowego, MB/s", "Сравнение линейного чтения, MB/s";
    at_position: "position: {}%", "Position: {}%", "posizione: {}%", "position : {}%", "posición: {}%", "położenie: {}%", "положение: {}%";
    table: "Table", "Tabelle", "Tabella", "Tableau", "Tabla", "Tabela", "Таблица";
}

/// Puts the values into the `{}` places, in order.
pub fn fill(template: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut parts = template.split("{}");
    let mut out = parts.next().unwrap_or("").to_string();
    for (part, value) in parts.zip(values) {
        out += &value.to_string();
        out += part;
    }
    out
}

pub fn block_size(kb: f64) -> String {
    if kb < 1024.0 { format!("{kb:.0} KB") } else { format!("{:.0} MB", kb / 1024.0) }
}

impl Texts {
    /// Name of a row of `ext_bench::WORKLOADS`.
    pub fn workload(&self, row: usize) -> &'static str {
        [self.pi, self.primes, "MD5", "SHA-1", "SHA-256", "CRC-32", self.sorting, "Mandelbrot (FPU)", self.ram_read, self.ram_write][row]
    }

    pub fn problem(&self, p: Problem) -> &'static str {
        match p {
            Problem::Open => self.problem_open,
            Problem::Geometry => self.problem_geometry,
            Problem::TooSmall => self.problem_small,
            Problem::Read => self.problem_read,
        }
    }

    pub fn pattern(&self, name: &'static str) -> &'static str {
        match name {
            "address" => self.pattern_address,
            "random" => self.pattern_random,
            bits => bits,
        }
    }

    pub fn phase(&self, p: Phase) -> String {
        match p {
            Phase::Starting => self.running_extended.into(),
            Phase::Workload { row, all } => format!("{}, {}", self.workload(row), if all { self.all_cores } else { self.one_core }),
            Phase::Latency { kb } => fill(self.phase_latency, &[&block_size(kb as f64)]),
            Phase::Pattern(name) => fill(self.phase_pattern, &[&self.pattern(name)]),
            Phase::DiskSequential { kb } => fill(self.phase_sequential, &[&kb]),
            Phase::DiskAccess => self.phase_access.into(),
            Phase::DiskQueue => self.phase_queue.into(),
        }
    }

    pub fn or_unknown<'a>(&self, s: &'a str) -> &'a str {
        if s.is_empty() { self.unknown } else { s }
    }

    pub fn disk_model<'a>(&self, d: &'a Disk) -> &'a str {
        if d.model.is_empty() { self.unknown_disk } else { &d.model }
    }

    /// "Model (465.8 GB, SATA)"
    pub fn disk_details(&self, d: &Disk) -> String {
        let bus = if d.bus.is_empty() { String::new() } else { format!(", {}", d.bus) };
        format!("{} ({:.1} GB{bus})", self.disk_model(d), d.size_gb)
    }

    pub fn cdrom(&self, info: &SysInfo) -> String {
        if info.cdrom.is_empty() {
            return self.none_detected.into();
        }
        let one = |(letter, label): &(char, String)| format!("{letter}: {}", if label.is_empty() { self.no_media } else { label });
        info.cdrom.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    /// "up 5d 07:09"
    pub fn uptime(&self, ms: u64) -> String {
        let minutes = ms / 60_000;
        format!("{} {}{} {:02}:{:02}", self.up, minutes / 1440, self.day, minutes / 60 % 24, minutes % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_selection() {
        assert_eq!(Lang::from_langid(0x0415), Lang::Pl);
        assert_eq!(Lang::from_langid(0x0C07), Lang::De); // Austria
        assert_eq!(Lang::from_langid(0x080A), Lang::Es); // Mexico
        assert_eq!(Lang::from_langid(0x0405), Lang::En); // Czech: not supported
        for l in Lang::ALL {
            assert_eq!(Lang::from_code(l.code()), Some(l));
            assert_eq!(l.texts().lang, l);
        }
        assert_eq!(Lang::from_code("xx"), None);
    }

    #[test]
    fn choice_is_remembered() {
        use windows_sys::Win32::System::Registry::RegDeleteKeyW;
        const KEY: &str = r"Software\WinSpeedSYS-unit-test"; // not the real settings
        assert_eq!(saved_choice(KEY), None);
        for choice in [Some(Lang::Ru), Some(Lang::En), None] {
            save_choice(KEY, choice);
            assert_eq!(saved_choice(KEY), choice);
        }
        // SAFETY: a valid string; deletes only the key made above.
        assert_eq!(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(KEY).as_ptr()) }, 0);
    }

    #[test]
    fn placeholders_match_english() {
        let count = |s: &str| s.matches("{}").count();
        for l in Lang::ALL {
            for ((key, en), (_, text)) in Lang::En.texts().all().into_iter().zip(l.texts().all()) {
                assert!(!text.is_empty() && count(en) == count(text), "{l:?} {key}: {text}");
                assert!(!text.contains(['"', '\\', '\n']), "{l:?} {key}: not safe in chart data");
            }
        }
        assert_eq!(fill("a {} b {}", &[&1, &"x"]), "a 1 b x");
    }

    /// Places with a fixed width in the UI (in characters).
    #[test]
    fn texts_fit_their_places() {
        const LIMITS: &[(usize, &[&str])] = &[
            (9, &["mem", "error_short"]),
            (13, &["used", "available", "commit", "single", "multi"]),
            (14, &["all_cores", "scaling"]),
            (
                17,
                &[
                    "processor",
                    "cache",
                    "memory_size",
                    "memory_bandwidth",
                    "page_file",
                    "gpu",
                    "gpu_memory",
                    "display_mode",
                    "system",
                    "os",
                    "machine",
                ],
            ),
            (
                16,
                &[
                    "average_seek",
                    "track_to_track",
                    "random_access",
                    "linear_read",
                    "linear_verify",
                    "buffered_read",
                    "random_read",
                    "peak_read",
                    "peak_write",
                    "peak_copy",
                ],
            ),
            (18, &["pi", "primes", "sorting", "ram_read", "ram_write"]),
            (24, &["about_html", "about_txt"]),
            (26, &["testing_memory", "index", "integer", "float", "tested_disk", "disk_test", "memory"]),
            (27, &["access_min", "access_median", "access_average", "access_p99", "access_max", "all_vs_one", "efficiency", "verified"]),
            (32, &["pattern_test", "pattern_hint", "score"]),
            (
                56,
                &[
                    "ready",
                    "ready_no_access",
                    "finished",
                    "finished_no_disk",
                    "no_access",
                    "menu_hint",
                    "problem_open",
                    "problem_geometry",
                    "problem_small",
                    "problem_read",
                ],
            ),
        ];
        for l in Lang::ALL {
            let texts = l.texts().all();
            for &(limit, keys) in LIMITS {
                for key in keys {
                    let text = texts.iter().find(|t| t.0 == *key).unwrap_or_else(|| panic!("no key {key}")).1;
                    assert!(text.chars().count() <= limit, "{l:?} {key} > {limit}: {text}");
                }
            }
        }
    }
}
