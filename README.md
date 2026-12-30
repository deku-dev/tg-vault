# TgVault

Android-додаток на **Rust + Tauri v2** для підключення до Telegram-акаунту (MTProto), індексації великих каналів/груп із картинками й AI-промптами, розумного кешування та миттєвого пошуку по тегах.

## Можливості

- **Вхід у Telegram прямо всередині додатку** (API ID/Hash → Телефон → Код → 2FA пароль, збереження сесії локально в JSON без сторонніх C-залежностей).
- **Вибір будь-якого каналу/групи** зі списку діалогів або за `@username` / `t.me/...`.
- **Розраховано на 100 000+ повідомлень**:
  - Двофазна фонова синхронізація (спочатку найновіші пости, потім поступовий backfill історії до самого початку).
  - Автоматична обробка `FLOOD_WAIT` з паузою та продовженням без втрати прогресу.
  - Індексація в **SQLite + FTS5** (пошук по десятках тисяч постів за лічені мілісекунди).
- **Парсер формату постів**:
  - Хештеги (`#nekoxl`, `#opus`, `#2x3`, `#16x9` тощо)
  - Автор і тег подачі (`🎨 От Shariy (#s422885414)`)
  - Промпт з цитат (Blockquote / Expandable Blockquote) + розбір на окремі теги зі зняттям ваг `(asaya minoru:0.4)` → `asaya minoru`, `(@iro (mywife sunny):0.3)` → `iro (mywife sunny)`
  - Посилання `Открыть в боте` (відкривається напряму в Telegram)
  - Лічильник реакцій 🔥 та коментарів
- **Потужний пошук**:
  - Повнотекстовий пошук + автодоповнення тегів з кількістю постів
  - Синтаксис: `1girl #nekoxl -nsfw author:Leaf "fine art"`
  - Фільтри по хештегах, формату (`2x3`, `16x9`, `1x1`…), автору, обраному ❤️
  - Сортування: Нові, Популярні 🔥, Старі, Рандом 🎲
- **Розумний LRU-кеш картинок**:
  - Миттєве blur-прев'ю з Telegram `PhotoStrippedSize` ще до завантаження картинки
  - Ліниве завантаження мініатюр по мірі скролу + повна якість при відкритті картки
  - Автооновлення протермінованих `file_reference` Telegram
  - Налаштовуваний ліміт кешу (256 МБ – 4 ГБ) з автоматичним LRU-витісненням
  - Збереження картинок у галерею Android (`Pictures/TgVault`)
- **Автооновлення APK через GitHub Releases**:
  - Автоперевірка нової версії на старті та в Налаштуваннях
  - Завантаження APK всередині додатку з прогрес-баром + запуск системного інсталятора Android в 1 тап (усі дані, сесія та кеш зберігаються при підписі тим самим keystore).

## Локальна збірка APK (Windows)

```powershell
.\build-apk.ps1
```

Готовий APK з'явиться в:
`src-tauri/gen/android/app/build/outputs/apk/universal/release/` або `arm64/release/`.

## Налаштування автооновлень через GitHub Releases

1. Згенеруйте постійний release keystore (один раз), щоб Android дозволяв оновлювати додаток поверх старої версії без видалення даних:
   ```powershell
   keytool -genkey -v -keystore release.keystore -alias tgvault -keyalg RSA -keysize 2048 -validity 10000
   ```
2. Закодуйте `release.keystore` у base64:
   ```powershell
   [Convert]::ToBase64String([IO.File]::ReadAllBytes("release.keystore")) | Set-Clipboard
   ```
3. У репозиторії GitHub (`Settings → Secrets and variables → Actions`) додайте 4 секрети:
   - `ANDROID_KEYSTORE_BASE64`
   - `ANDROID_KEYSTORE_PASSWORD`
   - `ANDROID_KEY_ALIAS` (`tgvault`)
   - `ANDROID_KEY_PASSWORD`
4. Для випуску нової версії оновіть `version` у `src-tauri/tauri.conf.json` та `src-tauri/Cargo.toml`, і запуште тег:
   ```bash
   git tag v0.2.0
   git push origin v0.2.0
   ```
   GitHub Actions автоматично збере підписаний APK і опублікує Release, а додаток на телефоні сам запропонує оновитися!
