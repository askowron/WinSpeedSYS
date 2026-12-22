"""Builds README.md, readme/README.<lang>.md and the web site in docs/.

    python tools/build_docs.py                  texts only
    python tools/build_docs.py --shots FOLDER   pictures and sample reports too (needs Pillow)

FOLDER is filled by the `complete_runs` test, see "Docs and release" in CLAUDE.md.
Edit the texts here, never in the generated files.
"""

import argparse
import html
import re
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REPO = "https://github.com/askowron/WinSpeedSYS"
SITE = "https://askowron.github.io/WinSpeedSYS/"
DOWNLOAD = REPO + "/releases/latest/download/WinSpeedSYS.exe"
LANGS = {"en": "English", "de": "Deutsch", "it": "Italiano", "fr": "Français", "es": "Español", "pl": "Polski", "ru": "Русский"}

# Lists follow the order of the program's own screens. Labels equal those in i18n.rs.
T = {
    "en": dict(
        headline="How many 386DX-40s fit in your PC?",
        lead="WinSpeedSYS tests the processor, memory and disks of a Windows PC and shows it all in one window styled after the DOS tool SpeedSys.",
        download="Download WinSpeedSYS.exe", source="Source code",
        needs="Windows 10 or 11, 64-bit. A single file, nothing to install.",
        quick="Quick test", extended="Extended test", sample="Open a sample report",
        quick_list=["Processor index, where 1 is a 386DX-40, next to processors from three decades",
                    "Memory read, write and copy speed for blocks from 8 KB to 64 MB",
                    "Disk seek time, linear read speed and a sweep across the whole drive"],
        ext_list=["Ten tasks on one core and on all cores, from Pi and prime numbers to SHA-256 and Mandelbrot; every result is checked",
                  "A score where 1000 is one core of a Core i7-9700",
                  "Memory access time from 4 KB to 128 MB and a memory check with six patterns",
                  "Disk reads with blocks from 4 KB to 4 MB, random 4 KB reads and access times"],
        reports="Reports", reports_text="F5 saves the results next to the program: as a web page with charts or as plain text.",
        safe="Your disks are only read", safe_text="WinSpeedSYS opens drives without write access, so a test cannot change your data. Direct disk reads are the reason why Windows asks for administrator rights.",
        first="First start", first_text="The program is not digitally signed, so Windows SmartScreen may warn you. Choose \"More info\", then \"Run anyway\". SHA256SUMS.txt in the release lets you check the file.",
        keys="Keys", key=["Quick test", "Stop", "Disk", "Report", "Extended test", "View", "CRT effect", "Language", "Exit", "Full screen"],
        languages="Seven languages", languages_text="English, German, Italian, French, Spanish, Polish and Russian. The program follows the language of Windows; F9 changes it.",
        note="The disk in the pictures is a 1 GB test file. The processors and drives shown for comparison are approximate values.",
        build="Build from source", build_text="You need Rust with the MSVC toolchain.",
        license="License", license_text="Free software under the MIT license. An independent project, not affiliated with the authors of SpeedSys.",
        picture="WinSpeedSYS after the {}"),
    "de": dict(
        headline="Wie viele 386DX-40 stecken in deinem PC?",
        lead="WinSpeedSYS testet Prozessor, Speicher und Laufwerke eines Windows-PCs und zeigt alles in einem Fenster im Stil des DOS-Programms SpeedSys.",
        download="WinSpeedSYS.exe herunterladen", source="Quellcode",
        needs="Windows 10 oder 11, 64 Bit. Eine einzige Datei, keine Installation.",
        quick="Schnelltest", extended="Erweiterter Test", sample="Beispielbericht öffnen",
        quick_list=["Prozessorindex, bei dem 1 einem 386DX-40 entspricht, im Vergleich mit Prozessoren aus drei Jahrzehnten",
                    "Lese-, Schreib- und Kopiertempo des Speichers für Blöcke von 8 KB bis 64 MB",
                    "Suchzeit und lineares Lesetempo der Platte sowie ein Durchlauf über das ganze Laufwerk"],
        ext_list=["Zehn Aufgaben auf einem Kern und auf allen Kernen, von Pi und Primzahlen bis SHA-256 und Mandelbrot; jedes Ergebnis wird geprüft",
                  "Eine Punktzahl, bei der 1000 einem Kern eines Core i7-9700 entspricht",
                  "Speicherzugriffszeit von 4 KB bis 128 MB und eine Speicherprüfung mit sechs Mustern",
                  "Lesen der Platte mit Blöcken von 4 KB bis 4 MB, zufällige 4-KB-Zugriffe und Zugriffszeiten"],
        reports="Berichte", reports_text="F5 speichert die Ergebnisse neben dem Programm: als Webseite mit Diagrammen oder als reinen Text.",
        safe="Deine Laufwerke werden nur gelesen", safe_text="WinSpeedSYS öffnet Laufwerke ohne Schreibzugriff, ein Test kann deine Daten also nicht verändern. Wegen des direkten Lesens fragt Windows nach Administratorrechten.",
        first="Erster Start", first_text="Das Programm ist nicht digital signiert, daher kann Windows SmartScreen warnen. Wähle „Weitere Informationen“ und dann „Trotzdem ausführen“. Mit SHA256SUMS.txt aus dem Release kannst du die Datei prüfen.",
        keys="Tasten", key=["Schnelltest", "Stopp", "Platte", "Bericht", "Erweiterter Test", "Ansicht", "CRT-Effekt", "Sprache", "Ende", "Vollbild"],
        languages="Sieben Sprachen", languages_text="Englisch, Deutsch, Italienisch, Französisch, Spanisch, Polnisch und Russisch. Das Programm folgt der Sprache von Windows; F9 ändert sie.",
        note="Die Platte in den Bildern ist eine 1 GB große Testdatei. Die Vergleichswerte für Prozessoren und Laufwerke sind Richtwerte.",
        build="Selbst kompilieren", build_text="Du brauchst Rust mit der MSVC-Toolchain.",
        license="Lizenz", license_text="Freie Software unter der MIT-Lizenz. Ein unabhängiges Projekt ohne Verbindung zu den Autoren von SpeedSys.",
        picture="WinSpeedSYS, Ergebnis: {}"),
    "it": dict(
        headline="Quanti 386DX-40 ci sono nel tuo PC?",
        lead="WinSpeedSYS mette alla prova processore, memoria e dischi di un PC Windows e mostra tutto in un'unica finestra nello stile di SpeedSys, il programma per DOS.",
        download="Scarica WinSpeedSYS.exe", source="Codice sorgente",
        needs="Windows 10 o 11, 64 bit. Un solo file, nessuna installazione.",
        quick="Test rapido", extended="Test esteso", sample="Apri un rapporto di esempio",
        quick_list=["Indice del processore, dove 1 è un 386DX-40, a confronto con processori di tre decenni",
                    "Velocità di lettura, scrittura e copia della memoria per blocchi da 8 KB a 64 MB",
                    "Tempo di ricerca e lettura lineare del disco, più una scansione dell'intera unità"],
        ext_list=["Dieci prove su un core e su tutti i core, da Pi greco e numeri primi a SHA-256 e Mandelbrot; ogni risultato viene verificato",
                  "Un punteggio in cui 1000 è un core di un Core i7-9700",
                  "Tempo di accesso alla memoria da 4 KB a 128 MB e un controllo della memoria con sei schemi",
                  "Lettura del disco con blocchi da 4 KB a 4 MB, letture casuali da 4 KB e tempi di accesso"],
        reports="Rapporti", reports_text="F5 salva i risultati accanto al programma: come pagina web con grafici o come testo semplice.",
        safe="I tuoi dischi vengono solo letti", safe_text="WinSpeedSYS apre le unità senza accesso in scrittura, quindi un test non può modificare i tuoi dati. Windows chiede i diritti di amministratore perché i dischi vengono letti direttamente.",
        first="Primo avvio", first_text="Il programma non ha una firma digitale, quindi Windows SmartScreen può mostrare un avviso. Scegli «Ulteriori informazioni» e poi «Esegui comunque». Con SHA256SUMS.txt, nella pagina della versione, puoi verificare il file.",
        keys="Tasti", key=["Test rapido", "Stop", "Disco", "Rapporto", "Test esteso", "Vista", "Effetto CRT", "Lingua", "Esci", "Schermo intero"],
        languages="Sette lingue", languages_text="Inglese, tedesco, italiano, francese, spagnolo, polacco e russo. Il programma segue la lingua di Windows; F9 la cambia.",
        note="Il disco nelle immagini è un file di prova da 1 GB. I valori di confronto di processori e unità sono indicativi.",
        build="Compilare dal sorgente", build_text="Serve Rust con la toolchain MSVC.",
        license="Licenza", license_text="Software libero con licenza MIT. Un progetto indipendente, non collegato agli autori di SpeedSys.",
        picture="WinSpeedSYS dopo il {}"),
    "fr": dict(
        headline="Combien de 386DX-40 dans votre PC ?",
        lead="WinSpeedSYS teste le processeur, la mémoire et les disques d'un PC Windows et affiche tout dans une seule fenêtre, dans le style de SpeedSys, l'outil pour DOS.",
        download="Télécharger WinSpeedSYS.exe", source="Code source",
        needs="Windows 10 ou 11, 64 bits. Un seul fichier, rien à installer.",
        quick="Test rapide", extended="Test étendu", sample="Ouvrir un exemple de rapport",
        quick_list=["Indice du processeur, où 1 correspond à un 386DX-40, comparé à des processeurs de trois décennies",
                    "Vitesse de lecture, d'écriture et de copie de la mémoire pour des blocs de 8 Ko à 64 Mo",
                    "Temps de recherche et lecture linéaire du disque, plus un balayage de tout le disque"],
        ext_list=["Dix tâches sur un cœur puis sur tous les cœurs, de Pi et des nombres premiers à SHA-256 et Mandelbrot ; chaque résultat est vérifié",
                  "Un score où 1000 correspond à un cœur d'un Core i7-9700",
                  "Temps d'accès à la mémoire de 4 Ko à 128 Mo et contrôle de la mémoire avec six motifs",
                  "Lecture du disque par blocs de 4 Ko à 4 Mo, lectures aléatoires de 4 Ko et temps d'accès"],
        reports="Rapports", reports_text="F5 enregistre les résultats à côté du programme : en page web avec graphiques ou en texte brut.",
        safe="Vos disques sont seulement lus", safe_text="WinSpeedSYS ouvre les disques sans accès en écriture : un test ne peut pas modifier vos données. Windows demande les droits d'administrateur parce que les disques sont lus directement.",
        first="Premier lancement", first_text="Le programme n'est pas signé numériquement, Windows SmartScreen peut donc afficher un avertissement. Choisissez « Informations complémentaires », puis « Exécuter quand même ». SHA256SUMS.txt, joint à la version, permet de vérifier le fichier.",
        keys="Touches", key=["Test rapide", "Arrêt", "Disque", "Rapport", "Test étendu", "Vue", "Effet CRT", "Langue", "Quitter", "Plein écran"],
        languages="Sept langues", languages_text="Anglais, allemand, italien, français, espagnol, polonais et russe. Le programme suit la langue de Windows ; F9 permet d'en changer.",
        note="Le disque des images est un fichier de test de 1 Go. Les valeurs de comparaison des processeurs et des disques sont indicatives.",
        build="Compiler le code source", build_text="Il faut Rust avec la chaîne d'outils MSVC.",
        license="Licence", license_text="Logiciel libre sous licence MIT. Un projet indépendant, sans lien avec les auteurs de SpeedSys.",
        picture="WinSpeedSYS après le {}"),
    "es": dict(
        headline="¿Cuántos 386DX-40 caben en tu PC?",
        lead="WinSpeedSYS prueba el procesador, la memoria y los discos de un PC con Windows y lo muestra todo en una sola ventana al estilo de SpeedSys, la herramienta para DOS.",
        download="Descargar WinSpeedSYS.exe", source="Código fuente",
        needs="Windows 10 u 11, 64 bits. Un solo archivo, sin instalación.",
        quick="Test rápido", extended="Test ampliado", sample="Abrir un informe de ejemplo",
        quick_list=["Índice del procesador, donde 1 es un 386DX-40, comparado con procesadores de tres décadas",
                    "Velocidad de lectura, escritura y copia de la memoria con bloques de 8 KB a 64 MB",
                    "Tiempo de búsqueda y lectura lineal del disco, y un barrido por toda la unidad"],
        ext_list=["Diez tareas en un núcleo y en todos los núcleos, desde Pi y números primos hasta SHA-256 y Mandelbrot; cada resultado se comprueba",
                  "Una puntuación en la que 1000 es un núcleo de un Core i7-9700",
                  "Tiempo de acceso a la memoria de 4 KB a 128 MB y una comprobación de la memoria con seis patrones",
                  "Lectura del disco con bloques de 4 KB a 4 MB, lecturas aleatorias de 4 KB y tiempos de acceso"],
        reports="Informes", reports_text="F5 guarda los resultados junto al programa: como página web con gráficos o como texto sin formato.",
        safe="Tus discos solo se leen", safe_text="WinSpeedSYS abre las unidades sin acceso de escritura, así que una prueba no puede cambiar tus datos. Windows pide permisos de administrador porque los discos se leen directamente.",
        first="Primer inicio", first_text="El programa no tiene firma digital, así que Windows SmartScreen puede mostrar un aviso. Elige «Más información» y luego «Ejecutar de todas formas». Con SHA256SUMS.txt, incluido en la versión, puedes comprobar el archivo.",
        keys="Teclas", key=["Test rápido", "Parar", "Disco", "Informe", "Test ampliado", "Vista", "Efecto CRT", "Idioma", "Salir", "Pantalla completa"],
        languages="Siete idiomas", languages_text="Inglés, alemán, italiano, francés, español, polaco y ruso. El programa sigue el idioma de Windows; F9 lo cambia.",
        note="El disco de las imágenes es un archivo de prueba de 1 GB. Los valores de comparación de procesadores y unidades son orientativos.",
        build="Compilar el código", build_text="Necesitas Rust con la cadena de herramientas MSVC.",
        license="Licencia", license_text="Software libre con licencia MIT. Un proyecto independiente, sin relación con los autores de SpeedSys.",
        picture="WinSpeedSYS tras el {}"),
    "pl": dict(
        headline="Ile 386DX-40 mieści się w Twoim PC?",
        lead="WinSpeedSYS testuje procesor, pamięć i dyski komputera z Windows i pokazuje wszystko w jednym oknie w stylu SpeedSys, programu dla DOS-u.",
        download="Pobierz WinSpeedSYS.exe", source="Kod źródłowy",
        needs="Windows 10 lub 11, 64-bitowy. Jeden plik, bez instalacji.",
        quick="Szybki test", extended="Test rozszerzony", sample="Otwórz przykładowy raport",
        quick_list=["Indeks procesora, w którym 1 to 386DX-40, na tle procesorów z trzech dekad",
                    "Szybkość odczytu, zapisu i kopiowania pamięci dla bloków od 8 KB do 64 MB",
                    "Czas dostępu i liniowy odczyt dysku oraz przebieg przez cały dysk"],
        ext_list=["Dziesięć zadań na jednym rdzeniu i na wszystkich, od liczby Pi i liczb pierwszych po SHA-256 i Mandelbrota; każdy wynik jest sprawdzany",
                  "Punktacja, w której 1000 to jeden rdzeń Core i7-9700",
                  "Czas dostępu do pamięci od 4 KB do 128 MB i kontrola pamięci sześcioma wzorcami",
                  "Odczyt dysku blokami od 4 KB do 4 MB, losowe odczyty 4 KB i czasy dostępu"],
        reports="Raporty", reports_text="F5 zapisuje wyniki obok programu: jako stronę WWW z wykresami albo jako zwykły tekst.",
        safe="Dyski są tylko odczytywane", safe_text="WinSpeedSYS otwiera dyski bez prawa zapisu, więc test nie może zmienić Twoich danych. Windows prosi o uprawnienia administratora, bo dyski są czytane bezpośrednio.",
        first="Pierwsze uruchomienie", first_text="Program nie jest podpisany cyfrowo, więc Windows SmartScreen może wyświetlić ostrzeżenie. Wybierz „Więcej informacji”, a potem „Uruchom mimo to”. Plik można sprawdzić za pomocą SHA256SUMS.txt z wydania.",
        keys="Klawisze", key=["Szybki test", "Stop", "Dysk", "Raport", "Test rozszerzony", "Widok", "Efekt CRT", "Język", "Wyjście", "Pełny ekran"],
        languages="Siedem języków", languages_text="Angielski, niemiecki, włoski, francuski, hiszpański, polski i rosyjski. Program używa języka Windows; F9 go zmienia.",
        note="Dysk na zrzutach to plik testowy o rozmiarze 1 GB. Wartości porównawcze procesorów i dysków są orientacyjne.",
        build="Kompilacja ze źródeł", build_text="Potrzebny jest Rust z narzędziami MSVC.",
        license="Licencja", license_text="Wolne oprogramowanie na licencji MIT. Niezależny projekt, niezwiązany z autorami SpeedSys.",
        picture="WinSpeedSYS, wynik: {}"),
    "ru": dict(
        headline="Сколько 386DX-40 поместится в вашем ПК?",
        lead="WinSpeedSYS проверяет процессор, память и диски компьютера с Windows и показывает всё в одном окне в стиле SpeedSys, программы для DOS.",
        download="Скачать WinSpeedSYS.exe", source="Исходный код",
        needs="Windows 10 или 11, 64-разрядная. Один файл, установка не нужна.",
        quick="Быстрый тест", extended="Полный тест", sample="Открыть пример отчёта",
        quick_list=["Индекс процессора, где 1 соответствует 386DX-40, в сравнении с процессорами трёх десятилетий",
                    "Скорость чтения, записи и копирования памяти для блоков от 8 КБ до 64 МБ",
                    "Время поиска и линейное чтение диска, а также проход по всему диску"],
        ext_list=["Десять задач на одном ядре и на всех ядрах, от числа Пи и простых чисел до SHA-256 и Мандельброта; каждый результат проверяется",
                  "Оценка, в которой 1000 соответствует одному ядру Core i7-9700",
                  "Время доступа к памяти от 4 КБ до 128 МБ и проверка памяти шестью шаблонами",
                  "Чтение диска блоками от 4 КБ до 4 МБ, случайное чтение по 4 КБ и время доступа"],
        reports="Отчёты", reports_text="F5 сохраняет результаты рядом с программой: в виде веб-страницы с графиками или простого текста.",
        safe="Диски только читаются", safe_text="WinSpeedSYS открывает диски без права записи, поэтому тест не может изменить ваши данные. Windows запрашивает права администратора, потому что диски читаются напрямую.",
        first="Первый запуск", first_text="У программы нет цифровой подписи, поэтому Windows SmartScreen может показать предупреждение. Выберите «Подробнее», затем «Выполнить в любом случае». Проверить файл можно с помощью SHA256SUMS.txt из выпуска.",
        keys="Клавиши", key=["Быстрый тест", "Стоп", "Диск", "Отчёт", "Полный тест", "Вид", "Эффект ЭЛТ", "Язык", "Выход", "Полный экран"],
        languages="Семь языков", languages_text="Английский, немецкий, итальянский, французский, испанский, польский и русский. Программа использует язык Windows; F9 меняет его.",
        note="Диск на снимках — это тестовый файл размером 1 ГБ. Значения процессоров и дисков для сравнения приблизительные.",
        build="Сборка из исходного кода", build_text="Нужен Rust с инструментами MSVC.",
        license="Лицензия", license_text="Свободная программа по лицензии MIT. Независимый проект, не связанный с авторами SpeedSys.",
        picture="WinSpeedSYS, результат: {}"),
}
KEYS = ["F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11"]


def readme(lang):
    t = T[lang]
    up = "" if lang == "en" else "../"
    link = lambda l: f"{up}README.md" if l == "en" else (f"readme/README.{l}.md" if lang == "en" else f"README.{l}.md")
    langs = " | ".join(f"**{n}**" if l == lang else f"[{n}]({link(l)})" for l, n in LANGS.items())
    site = SITE + ("" if lang == "en" else f"{lang}/")
    items = lambda key: "\n".join(f"- {x}" for x in t[key])
    shot = lambda view, key: f"![{t['picture'].format(t[key])}]({up}docs/img/{lang}_{view}.webp)"
    keys = "\n".join(f"| <kbd>{k}</kbd> | {name} |" for k, name in zip(KEYS, t["key"]))
    return f"""<!-- Generated by tools/build_docs.py -->
# WinSpeedSYS

{langs}

{t['lead']}

**[{t['download']}]({DOWNLOAD})** | [{site.removeprefix('https://')}]({site})

{t['needs']}

{shot('quick', 'quick')}

## {t['quick']} (F2)

{items('quick_list')}

## {t['extended']} (F6)

{items('ext_list')}

{shot('ext', 'extended')}

<sub>{t['note']}</sub>

## {t['reports']}

{t['reports_text']} [{t['sample']}]({SITE}report/{lang}.html)

[![{t['reports']}]({up}docs/img/{lang}_report.webp)]({SITE}report/{lang}.html)

## {t['safe']}

{t['safe_text']}

## {t['first']}

{t['first_text']}

## {t['keys']}

| | |
|---|---|
{keys}

## {t['languages']}

{t['languages_text']}

## {t['build']}

{t['build_text']}

```
cd rust
cargo build --release
```

## {t['license']}

{t['license_text']} [LICENSE]({up}LICENSE)
"""


def text(s):
    """HTML text; a number stays on one line with its unit."""
    return re.sub(r"(\d) (?=[KMGКМГ][BoБ]\b)", "\\1&nbsp;", html.escape(s))


def page(lang):
    t = {k: [text(x) for x in v] if isinstance(v, list) else text(v) for k, v in T[lang].items()}
    base = "" if lang == "en" else "../"
    headline = re.sub(r"386DX-40s?", r"<span>\g<0></span>", t["headline"])  # no line break inside
    path = lambda l: base + ("" if l == "en" else f"{l}/") or "./"
    langs = "".join(f'<a href="{path(l)}" lang="{l}" hreflang="{l}"{" aria-current=page" if l == lang else ""}>{n}</a>' for l, n in LANGS.items())
    alternates = "".join(f'<link rel="alternate" hreflang="{l}" href="{SITE}{"" if l == "en" else l + "/"}">\n' for l in LANGS)
    items = lambda key: "".join(f"<li>{x}</li>" for x in t[key])
    keys = "".join(f"<div><dt><kbd>{k}</kbd></dt><dd>{name}</dd></div>" for k, name in zip(KEYS, t["key"]))
    shot = lambda view, key, more: (
        f'<a class="shot {view}" href="{base}img/{lang}_{view}.webp"><img src="{base}img/{lang}_{view}.webp" '
        f'width="1600" height="993" alt="{t["picture"].format(t[key])}"{more}></a>')
    return f"""<!DOCTYPE html>
<!-- Generated by tools/build_docs.py -->
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>WinSpeedSYS: {t['headline']}</title>
<meta name="description" content="{t['lead']}">
<meta name="theme-color" content="#000000">
<meta property="og:title" content="WinSpeedSYS">
<meta property="og:description" content="{t['lead']}">
<meta property="og:image" content="{SITE}img/social.jpg">
<meta name="twitter:card" content="summary_large_image">
<link rel="canonical" href="{SITE}{'' if lang == 'en' else lang + '/'}">
{alternates}<link rel="icon" href="{base}icon.svg">
<link rel="stylesheet" href="{base}style.css">
</head>
<body>
<header>
<a class="name" href="{path(lang)}"><img src="{base}icon.svg" width="28" height="28" alt="">WinSpeedSYS</a>
<nav>{langs}</nav>
</header>
<main>
<section class="hero">
<h1>{headline}</h1>
<div>
<p>{t['lead']}</p>
<p class="actions"><a class="button" href="{DOWNLOAD}">{t['download']}</a> <a href="{REPO}">{t['source']}</a></p>
<p class="small">{t['needs']}</p>
</div>
</section>
<section class="screen">
<input type="radio" name="view" id="v1" checked><label for="v1">{t['quick']}</label>
<input type="radio" name="view" id="v2"><label for="v2">{t['extended']}</label>
{shot('quick', 'quick', '')}
{shot('ext', 'extended', ' loading="lazy"')}
<p class="small">{t['note']}</p>
</section>
<div class="panels">
<section class="panel cpu"><h2><kbd>F2</kbd> {t['quick']}</h2><ul>{items('quick_list')}</ul></section>
<section class="panel math"><h2><kbd>F6</kbd> {t['extended']}</h2><ul>{items('ext_list')}</ul></section>
<section class="panel info wide"><h2><kbd>F5</kbd> {t['reports']}</h2><div><p>{t['reports_text']}</p><p><a href="{base}report/{lang}.html">{t['sample']}</a></p></div>
<a href="{base}report/{lang}.html" tabindex="-1" aria-hidden="true"><img src="{base}img/{lang}_report.webp" width="1200" height="900" loading="lazy" alt=""></a></section>
<section class="panel disk"><h2>{t['safe']}</h2><p>{t['safe_text']}</p></section>
<section class="panel mem"><h2>{t['first']}</h2><p>{t['first_text']}</p><p><a href="{REPO}/releases/latest">SHA256SUMS.txt</a></p></section>
<section class="panel mem"><h2><kbd>F9</kbd> {t['languages']}</h2><p>{t['languages_text']}</p></section>
<section class="panel info"><h2>{t['keys']}</h2><dl>{keys}</dl></section>
</div>
</main>
<footer><p>{t['license_text']} <a href="{REPO}/blob/main/LICENSE">{t['license']}</a></p></footer>
</body>
</html>
"""


def pictures(shots):
    from PIL import Image
    img, rep = ROOT / "docs/img", ROOT / "docs/report"
    img.mkdir(parents=True, exist_ok=True)
    rep.mkdir(exist_ok=True)
    for lang in LANGS:
        for view in ("quick", "ext"):
            Image.open(shots / f"{lang}_{view}.bmp").convert("RGB").save(img / f"{lang}_{view}.webp", quality=88, method=6)
        Image.open(shots / f"report_{lang}.png").convert("RGB").save(img / f"{lang}_report.webp", quality=88, method=6)
        shutil.copyfile(shots / f"report_{lang}.html", rep / f"{lang}.html")
    Image.open(shots / "en_quick.bmp").convert("RGB").crop((0, 0, 1600, 840)).resize((1200, 630)).save(img / "social.jpg", quality=88)


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--shots", type=Path)
    shots = parser.parse_args().shots
    if shots:
        pictures(shots)
    assert all(t.keys() == T["en"].keys() and len(t["key"]) == len(KEYS) for t in T.values())
    for lang in LANGS:
        write(ROOT / ("README.md" if lang == "en" else f"readme/README.{lang}.md"), readme(lang))
        write(ROOT / "docs" / ("" if lang == "en" else lang) / "index.html", page(lang))
