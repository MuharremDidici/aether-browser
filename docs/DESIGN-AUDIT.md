# Aether Browser — Tasarım, UX ve Mimari Adli Denetim Raporu

> **v4.6.2 Güncel Durum Notu:** Bu belgenin Bölüm 1–8 içeriği ilk adli denetimin tarihsel anlık görüntüsüdür. Bölüm 9 ve Bölüm 9.7'de belgelendiği üzere **`src/shared/design-tokens.json` aktif tek kaynaktır**: `scripts/sync-design-tokens.mjs` betiği `src/shared/generatedTokens.ts` çıktısını üretir ve `pnpm run tokens:check` hem `crates/aether-shell-native/src/layout/mod.rs` (`17/17`) hem de `crates/aether-shell-native/src/theme/tokens.rs` senkronizasyonunu CI'da doğrular. Varsayılan vurgu rengi `'cobalt'`, `ECO_MODE_PRESETS['ultra-eco']` (`hardwareAcceleration: true`, `trySuspendDelaySecs: 5`, `reduceMotion: true`), 11/11 temada semantik rozet + `.aether-favicon-tone-0..6` WCAG matrisi, sakin 3 kartlı NTP varsayılanı ve 2 satırlı `AiPanelToolStrip` v4.6.2'de tamamlanmıştır.

**Kapsam:** Üretim renderer arayüzü (`src/renderer/src/`), tasarım token zinciri (`src/shared/design-tokens.json`, `tailwind.config.js`, `src/renderer/src/index.css`, `src/renderer/src/utils/theme.ts`), ana kabuk ekran görüntüsü (`tabLayout='vertical'`, `chromeStyle='spatial'`, çerçeveli/büyütülmemiş pencere, sağ ray açık) ve native kabuk bağlantı sınırları (`crates/aether-app/Cargo.toml`).

**Yöntem ve Kapsam Notu:** Aşağıdaki sayısal metrikler farklı denetim katmanlarından elde edilmiştir ve kapsadığı dosya kümeleri birbirinden farklıdır; karşılaştırma yaparken kapsam farkı dikkate alınmalıdır:

| Kapsam Etiketi | Dosya / Satır | İçerik |
| :--- | :---: | :--- |
| **Renderer tam tarama (test hariç)** | 307 dosya | `src/renderer/src/` içindeki tüm test dışı `.ts`, `.tsx`, `.css`, `.html` dosyaları |
| **UI bileşen taraması (slop / klişe)** | 289 dosya / 215 `.tsx` | `i18n/locales/`, `services/previewFallback/` ve `__tests__/` hariç UI katmanı |
| **Yüzeyler arası bütünlük taraması** | 76 dosya / 29.866 satır (+5 overlay / 1.429 satır = **81 dosya / 31.295 satır**) | `pages/`, `panels/`, `popovers/`, `popovers/workspace/` ve yardımcı overlay'ler (`Onboarding`, `Glance`, `Reader`, `Toast`, `ShellBanners`) |

---

## 1. Yönetici Özeti ve Puan Kartı

### 1.1 Genel Puan Tablosu

| Değerlendirme Ekseni | Puan (0–10) | Kısa Kanıt Özeti |
| :--- | :---: | :--- |
| **Tasarım Mimarisi & Token Sistemi** | **5.8 / 10** | Sıfır blur ve güçlü baz kontrast; ilk denetim anlık görüntüsünde `design-tokens.json` kopuktu *(güncel v4.6.2: `scripts/sync-design-tokens.mjs` üzerinden aktif)*, `chrome-*` / `tonal-*` çift sözlüğü parçalı, 1.981 arbitrary `text-[Npx]`, 4 somut runtime/tema hatası |
| **Görsel Modernlik & Zanaatkârlık** | **7.4 / 10** | Yerel `Inter Variable` + `JetBrains Mono Variable`, OpenType ayarları, `0` `backdrop-blur`, `0` `transition-all`, 8 dil RTL ve sakin obsidian kabuk; puan kıranlar: orantısız omnibox boşluğu, 986 adet `11px` tavanı ve mekanik micro-header tekrarı |
| **UX / Ergonomi & Bilgi Mimarisi** | **5.5 / 10** | Altyapı (`CommandPalette`, kısayollar, inset/cutout) güçlü; ancak varsayılan kabukta 3'lü kimlik çatışması, 320px/680px krom kaybı, ~660px boş üst şerit, bağlamsız `49`, zayıf aktif sekme kontrastı ve 3–5x mükerrer navigasyon var |
| **Tasarım Bütünlüğü (Yüzeyler Arası)** | **6.4 / 10** | 16/16 ana/dış popover `AnchoredPopover` üzerinde; fakat uygulama içinde 4 ayrı görsel dönem (A/B/C/D), 8 popover genişliği, 3 başlık ikonu kalıbı, 3 toggle mekanizması, `VaultHeader` istisnası ve sabit İngilizce metin kaçakları mevcut |
| **Anti-AI-Slop / Özgünlük** | **6.3 / 10** | **Efekt slop'u** çok temiz (~8/10: `0` blur, `0` `transition-all`, `<Sparkles>`: 1, `<Brain>`: 1); buna karşılık **yapısal/şablon slop'u** (~5/10: `AiAssistantPanel` chip soup, `VaultUnlockScreen` pricing-card klonu, `NtpBentoGrid`, 69 uppercase eyebrow ve hibrit pazarlama adlandırması) kimliği gölgeliyor |

**Genel Puan Hesabı:**
- **Eşit ağırlıklı ortalama:** `(5.8 + 7.4 + 5.5 + 6.4 + 6.3) / 5 = 31.4 / 5 = 6.28` → **`6.3 / 10`**
- **Duyarlılık notu (UX ve mimari ağırlıklı):** UX %25, Bütünlük %20, Mimari %20, Anti-Slop %20, Modernlik %15 ağırlıklandırıldığında `(0.25×5.5) + (0.20×6.4) + (0.20×5.8) + (0.20×6.3) + (0.15×7.4) = 6.185` → **`6.2 / 10`**.

### 1.2 30 Saniyelik Teşhis

Aether Browser'ın mühendislik temeli görsel görünümünden daha olgun: sıfır `backdrop-blur`, sıfır `transition-all`, gömülü değişken tipografi, 11 temada AAA'ya yakın yüksek kontrast, Win32 WebView2 inset/cutout senkronizasyonu ve disiplinli klavye kısayol altyapısı gerçek bir masaüstü ürün ciddiyeti gösteriyor. **Ana problem "kalitesiz efektler" değil, mimari ve editoryal disiplinsizlik:** aynı pencere içinde **Arc/Zen tarzı dikey ray**, **Opera tarzı sağ yardımcı ray** ve **SaaS tipi üst segmented kontrol (`Aktif Sayfa | Sekme Yönetimi`)** aynı anda açık; token zincirinde tek kaynak yok; 76 yüzey dosyasında 4 ayrı görsel dönem birlikte yaşıyor; `AiAssistantPanel`, `VaultUnlockScreen` ve `NtpBentoGrid` ise şablonlaştırılmış dashboard/chip-soup kalıplarına kayıyor.

Bu denetimde en yüksek kaldıraçlı gerçek şudur: **sıfırdan yeniden tasarım gerekmiyor.** Mevcut güçlü zemin üzerine sağ rayın varsayılan olarak gizlenmesi, üst çubuk ve footer sıkışıklığının giderilmesi, 4 runtime bug'ının kapatılması, token/primitive zincirinin tek kaynağa bağlanması ve 3 şablon yoğun yüzeyin sadeleştirilmesi puanı hızlıca **8+/10** bandına taşıyabilir.

### 1.3 Mevcut Mimari vs. Hedef Mimari

```mermaid
flowchart LR
  subgraph Current["Mevcut Durum (Parçalı 3 Taraflı Kabuk ve Kopuk Token Zinciri)"]
    direction TB
    T0["design-tokens.json (ilk denetimde kopuk; v4.6.2'de aktif)"]
    T1["index.css (2.167 satır) + theme.ts (985 satır)"]
    T2["tailwind.config.js (12/13 tonal sınıfı ölü, textColor.accent gölgeli)"]
    T1 --> S1["Sol Dikey Çubuk (chrome-* / rounded-xl / 244px)"]
    T1 --> S2["Üst AuraCaptionBar (max-w-460 omnibox + 3 pill)"]
    T1 --> S3["Sağ Ray (tonal-* / Opera-tarzı 44px + 10 ikon)"]
    T2 --> D1["4 Görsel Dönem (A: chrome, B: tonal, C: border SaaS, D: WinUI-3)"]
    T0 -. "Bağlantı yok" .-> T1
  end

  subgraph Target["Hedef Durum (Tek Kaynaklı Token ve Sakin Tek Eksenli Kabuk)"]
    direction TB
    K0["design-tokens.json (codegen ile Tek Kaynak)"]
    K0 --> K1["index.css + tailwind.config.js + theme.ts (otomatik üretim)"]
    K1 --> C1["Birleşik Sol Dikey Çubuk (tonal-* / framed favicon / net aktif kontrast)"]
    K1 --> C2["Odaklı Üst Çubuk (ortalanmış geniş omnibox + tek Kontrol Merkezi)"]
    K1 --> C3["İsteğe Bağlı Sağ Panel (varsayılan gizli, yalnızca AI/Not/Okuma)"]
    K1 --> P1["Ortak Primitive Katmanı (PageHeader, EmptyState, AnchoredPopover 3 boyut)"]
  end

  Current -->|"P0 + P1 Konsolidasyon"| Target
```

---

## 2. Ekran Görüntüsü Adli Görsel Analizi

İncelenen ekran görüntüsü **`tabLayout='vertical'`**, **`chromeStyle='spatial'`**, **`framedCanvas=true`** (büyütülmemiş çerçeveli pencere) ve **sağ ray sabitlenmiş** (0 aktif web uygulaması, 10 araç ikonu) yapılandırmasını YouTube Premium TR koyu mod üzerinde göstermektedir.

### 2.1 Üst Çubuk (`AuraCaptionBar.tsx`) ve ~660 px Omnibox Boşluğu

- **Orantısız boşluk:** `src/renderer/src/components/AuraCaptionBar.tsx:53` yüksekliği `36px` olarak tutuyor. Ancak `src/renderer/src/components/Omnibox.tsx:369` satırındaki `captionInline` kapsayıcısı **`max-w-[460px]`** ile sabitlenmiş durumda. 1920px genişlikte üst çubuk (~1652px kullanılabilir alan) soldaki omnibox (~470px) ve sağdaki kontrol kümesi (`Aktif Sayfa | Sekme Yönetimi` ~230px + `Kontrol Merkezi` ~130px + `WindowControls` `3×46=138px`, `src/shared/design-tokens.json:29` → toplam ~520px) arasında **ortada ~660 px (üst çubuğun yaklaşık %40'ı)** tamamen ölü karanlık şerit bırakıyor.
- **Kör noktada gizlenen sayfa aksiyonları:** `captionInline` bekleme modundayken kalkan sayacı, yer imi, çeviri ve boost gibi sayfa içi aksiyonlar gizleniyor (`Omnibox.tsx:526-530`; `isCaptionActive` `:357`). Kullanıcı YouTube üzerinde o an kaç reklam/izleyici engellendiğini adres çubuğunda göremiyor.
- **3 etiketli pill'in karmaşası (`AuraCaptionBar.tsx:94-128`):**
  - `Aktif Sayfa | Sekme Yönetimi` anahtarı kalıcı bir ana navigasyon sekmesi gibi duruyor; oysa gerçekte yalnızca `setVisualSwitcherOpen(false/true)` çağırarak `VisualTabSwitcher` katmanını açıp kapatıyor. Sol ray zaten açık sekmeleri listelediği için bu çift etiketli anahtar hem yanıltıcı hem yer israfı.
  - `Kontrol Merkezi` pill'i (`src/renderer/src/components/chrome/ControlCenterPill.tsx`) ≥768px'te tam metin gösteriyor ve düzen/tema/Zen/Kalkan/Tünel/Eco/Oku/Böl/Medya/Kasa kısayollarını açıyor — sağ ray ve sol alt footer ile doğrudan örtüşüyor.
- **Neredeyse görünmez pencere düğmeleri:** `AuraCaptionBar.tsx:130` üzerinde çağrılan `WindowControls`, `text-chrome-muted` rengi ve ince `10×10px` çizgi kalınlığı nedeniyle koyu zeminde seçilmesi zor. Daha önemlisi çerçeveli modda sağ üst köşeden **8px içeride** konumlandığı için Fitts Yasası ihlali oluşturuyor.

### 2.2 Sol Dikey Sekme Çubuğu (`VerticalTabBar.tsx`)

- **Üst aksiyon satırı ve çalışma alanı şeridi:** `244px` başlıkta 6 adet `28×28px` ikon (`←`, `→`, `↻`, `Ara`, `Daralt`, `Otomatik Gizle`) yer alıyor. Altında `Kişisel` aktif çalışma alanı adı + rengiyle görünürken diğer 3 pasif çalışma alanı yalnızca ikon olarak çiziliyor; hover olmadan kimlikleri ayırt edilemiyor.
- **`HIZLI ERİŞİM` 4×2 ızgarası:** 8 koyu kutu içinde `SiteFavicon` `16×16px` boyutunda ve çerçevesiz (`framed` olmadan) çiziliyor. Ekran görüntüsünde `K`, kırmızı YouTube, beyaz X, GitHub, çok renkli Google, ince çizgili `W`, turuncu Reddit ve mavi `C` logoları büyük kutuların ortasında cılız ve ağırlık dengesizliğiyle yüzüyor.
- **`AÇIK SEKMELER` listesi ve kontrast zafiyeti:**
  - Aktif sekme `(8) YouTube` ile pasif sekmeler arasındaki yüzey ayrımı `--aether-tonal-tile` (`#22262a`) ile `--aether-surface` (`#191c1f`) / `--aether-sidebar-bg` (`#14171a`) kadar dar; ekran görüntüsünde aktif satır pasiflerden ilk bakışta ayrılmıyor.
  - Ekran görüntüsünde **3 özdeş `Ayarlar` sekmesi** alt alta açık duruyor (dahili sayfalarda tekilleştirme veya mevcut sekmeye odaklama yok). Altında uyutulmuş ay ikonlu `Monitör Fiyatları | En Ucuzu ...` ve `Aether Work` satırları bulunuyor; bölüm başlığındaki sayaç görsel sıkıştırmada `5` gibi okunurken listede **6 açık satır** mevcut (sayaç-liste tutarsızlığı incelenmeli).
  - `+ Yeni Sekme` satırı ve sağındaki `Ctrl+T` rozeti temiz ve okunaklı; fakat altındaki geniş alan boş koyu zemin olarak kalıyor.
- **Alt footer sıkışıklığı ve bağlamsız `49` (`VerticalRailFooter.tsx:110-180`; kalkan `:115-136`, `totalBlocked` `:135`, uyut `:138-169`, ayar `:172-180`):**
  - `244px` genişlikte `px-2` sonrası `226px` iç alan kalıyor. `[kalkan 49]` (~50px) + `[ay Boştakileri Uyut 1]` (~145px) + `[ayar 28px]` + boşluklar **~231px** tutarak satırı piksel sınırına sıkıştırıyor (`<220px` olunca etiket gizleniyor).
  - Kalkan ikonunun yanındaki **`49`** sayısı hiçbir birim veya etiket taşımıyor. Ekran görüntüsüne bakan yeni bir kullanıcı bunun 49 sekme mi, 49 MB mı, yoksa 49 engellenen izleyici mi olduğunu tooltip olmadan anlayamıyor.

### 2.3 Sağ Dikey İkon Rayı (`Sidebar.tsx:740-745`)

- Rayın üst kısmında **10 ikon** dizili (AI, Okuma Listesi, Hızlı Notlar | Yer İmleri, Geçmiş, İndirmeler, Parola Kasası, Performans | Ayarlar, daraltma oku). Varsayılan 4 web uygulaması açıldığında sayı **14'e** çıkıyor.
- **Panel vs. tam sayfa karışımı:** İlk 3 ikon sağ yan panel açarken ortadaki 5 ikon ve Ayarlar doğrudan **yeni tam sayfa sekmesi** açıyor; aynı görsel dikey rayda iki farklı navigasyon davranışı iç içe geçmiş.
- Alt kısımda pencere yüksekliğinin yaklaşık **%70'i (~700 px)** tamamen boş koyu dikey şerit olarak duruyor.

### 2.4 WebView Inset Estetiği ve Dark-on-Dark Ayrım Kaybı

- **Pozitif:** `cornerRadius: 12` yuvarlatılmış WebView2 sahnesi ve çerçeve boşlukları modern, sakin bir native pencere hissi veriyor.
- **Sorun:** Dış krom zemini `#111416` (`src/shared/design-tokens.json`) ile YouTube koyu modu `#0f0f0f` neredeyse özdeş parlaklıkta olduğu için sağ ve alt kenarlardaki sahne ayrımı neredeyse tamamen kayboluyor. İnce bir `1px` düşük opaklıklı iç sınır veya çok hafif yüzey kademesi eksikliği, WebView sınırını belirsizleştiriyor.

### 2.5 Viewport-to-Chrome Piksel Bütçesi

Hesaplama gerçek sabitlere dayanır: sol dış boşluk `8px` + varsayılan dikey ray `244px` (`src/renderer/src/components/chrome/vertical-tabs/types.ts:7`, min `180`, max `380`, daraltılmış kodda `w-14` = `56px`) + iç boşluklar `8+8px` + sağ ray `w-11` = `44px` (`Sidebar.tsx:744`) + sağ dış boşluk `8px` = **`320px`**. Maximize (`framedCanvas=false`) modda dış kenar payları düştüğünde **`288px`**. Sağ panel açıldığında varsayılan `DEFAULT_SIDEBAR_WIDTH = 360px` (`Sidebar.tsx:69`) eklenir → **`680px`**.

| Pencere Genişliği | Çerçeveli Krom (`320px`) / Web Alanı | Maximize Krom (`288px`) / Web Alanı | Çerçeveli + Sağ Panel Açık (`680px`) / Web Alanı |
| :---: | :---: | :---: | :---: |
| **1280 px** | `320 px` (**%25.0**) → `960 px` | `288 px` (**%22.5**) → `992 px` | `680 px` (**%53.1**) → **`600 px`** |
| **1366 px** | `320 px` (**%23.4**) → `1046 px` | `288 px` (**%21.1**) → `1078 px` | `680 px` (**%49.8**) → `686 px` |
| **1440 px** | `320 px` (**%22.2**) → `1120 px` | `288 px` (**%20.0**) → `1152 px` | `680 px` (**%47.2**) → `760 px` |
| **1920 px** | `320 px` (**%16.7**) → `1600 px` | `288 px` (**%15.0**) → `1632 px` | `680 px` (**%35.4**) → `1240 px` |

**Dikey krom bütçesi:** `AuraCaptionBar` `36px` + çerçeveli boşluklar `8+6+8 = 22px` = **`58px`** (`BookmarksBar` `32px` açıldığında `~96px`). Karşılaştırma için `UnifiedIslandBar` `44px` (kompakt `38px`), Klasik düzen `Titlebar (40) + Toolbar (44) = 84px`. Yatay kayıp dikey kayıptan çok daha ağır: 1280px dizüstü ekranda sağ panel açıldığında **tarayıcı kromu web içeriğinden daha geniş** kalıyor.

---

## 3. Tasarım Mimarisi ve Token Sistemi

*(Kapsam: `src/renderer/src/` içi **307** test dışı `.ts/.tsx/.css/.html` dosyası.)*

### 3.1 Token Zinciri Kopuklukları (`design-tokens.json` → `index.css` → `tailwind.config.js` → `theme.ts`)

1. **Tek kaynak yanılsaması *(tarihsel — v4.6.2'de `scripts/sync-design-tokens.mjs` ile aktif hale getirildi)*:** İlk denetim anında `src/shared/design-tokens.json` hiçbir yerde tüketilmiyordu; v4.6.2 itibarıyla `scripts/sync-design-tokens.mjs` ve `src/shared/generatedTokens.ts` üzerinden aktif codegen ve `pnpm run tokens:check` (`layout/mod.rs` + `theme/tokens.rs`) doğrulaması çalışmaktadır. *(Aşağıdaki satır sayıları ve drift notları ilk denetimin tarihsel kaydıdır.)*
2. **Ölçü sapması kanıtı:** `src/shared/design-tokens.json:33` satırında `"verticalRailCollapsedWidth": 52` yazarken, gerçek bileşen `src/renderer/src/components/VerticalTabBar.tsx:362` satırında `w-14` (`56px`) kullanıyor.
3. **JSON'da eksik katmanlar:** Ortak 17 temel anahtarda (`bg`, `surface`, `text` vb.) 11 temanın tamamı uyumlu olsa da `--aether-tonal-*`, `--aether-accent-text`, `--aether-sidebar-bg`, `--aether-border(-strong)`, `--aether-shadow-*`, `*-bg`/`*-border` semantik tonları, `--aether-switch-*`, `--reader-*` ve hareket tokenları (`--aether-dur-*`, `--aether-ease-*`) JSON'da hiç tanımlı değil.
4. **`index.css` tema blok eksikleri:**
   - `theme-rose-pine` ve `theme-forest` bloklarında `--aether-tonal-indigo` override edilmiş ama `--aether-tonal-indigo-hover` ve `--aether-tonal-indigo-fg` unutulmuş (JS yüklenmeden `.dark` kobalt `#7ca5f5` hover sızıyor).
   - `html.aether-private-mode.high-contrast` bloğunda 6 `--aether-tonal-surface-*` / `--aether-tonal-tile` tokenı eksik → HC olmayan erik yüzeyler (`#1b1823` / `#282334`) miras alınıyor.
   - `paper`, `midnight`, `rose-pine`, `forest` temalarında `--aether-accent-text` tanımlı değil.
5. **`tailwind.config.js` gölgelemesi ve eksikler:**
   - `tailwind.config.js:41-45` içindeki `textColor.accent.DEFAULT`, `colors.accent` (`tailwind.config.js:19-23`) altındaki `text-accent-fg`, `text-accent-hover`, `text-accent-text` sınıflarını gölgeliyor.
   - `tailwind.config.js:25-39` toplam 13 `tonal-*` rengi tanımlıyor; ancak TS/TSX tarafında **12'sinin kullanımı 0** (yalnızca `bg-tonal-tile` 601 kez kullanılıyor; geliştiriciler diğerleri için doğrudan `bg-[var(--aether-tonal-...)]` yazıyor).
   - `r-pill` (`src/shared/design-tokens.json:18`), semantik durum renkleri (`danger`/`warning`/`success`/`info`/`private`), `shadow-*` ve hareket süreleri Tailwind config'ine bağlanmamış.
   - `tailwind.config.js:57-64` içindeki `'r-sm'`, `'r-md'`, `'r-xl'`, `'r-2xl'` isimleri Tailwind'in yerleşik sağ-köşe utilities'i (`rounded-r-*`) ile kafa karıştırıcı ad çakışması yaratıyor (`AuraCaptionBar.tsx:96`, `Sidebar.tsx:744`).

### 3.2 Ölü ve Yanıltıcı Tokenlar

- `src/renderer/src/index.css:151-163` içindeki 13 semantik alias (`--bg-app`, `--bg-chrome`, `--text-primary`, `--border-subtle` vb.) TS/TSX'te **0** kez tüketiliyor.
- `--aether-tonal-indigo-fg` yalnızca `theme.ts` setter'ında geçiyor (0 tüketici; `--aether-tonal-on-indigo` ile mükerrer).
- `.bg-accent-soft\/40` gerçekte `0.07` alpha, `.bg-accent-soft\/60` ise `0.11` alpha üretiyor (sınıf adı değerle çelişiyor).
- `--aether-dur-*` ve `--aether-ease-*` (`index.css:144-148`) TS/TSX'te **0** kez kullanılıyor (yalnızca `index.css` içinde).
- `--r-xs` ve `--r-pill` için `index.css` içinde `var()` kullanımı **0**.
- Mod kancaları (`index.css:167-171`): `--mod-tab-height`, `--mod-chrome-density`, `--mod-accent-override` pratikte ölü.

### 3.3 Doğrulanan 4 Somut Çalışma Zamanı / Tema Hatası

| # | Hata | Dosya ve Satır | Somut Etki |
| :-: | :--- | :--- | :--- |
| 1 | **Mod token isim uyuşmazlığı** | `src/renderer/src/components/settings/ThemeAppearanceSection.tsx:81` (ve `src/renderer/src/components/settings/theme/ModsManagerCard.tsx:127`) vs `src/renderer/src/index.css:166` | Varsayılan ve placeholder **`--mod-radius`** (`14px`) üretiyor; oysa CSS yalnızca birimsiz çarpan **`--mod-radius-scale`** tüketiyor. Kullanıcıların eklediği radius modları sessizce çalışmıyor. |
| 2 | **`applyThemeToDocument()` eksik argümanları** | `src/renderer/src/components/settings/ThemeAppearanceSection.tsx:174,182,207,211,226` (ve `ThemePresetsCard.tsx:154,162`) | Fonksiyon yalnızca 5 argümanla çağrılıyor; `workspaceTintHex`, `isPrivateMode`, `micaBackdrop` ve `studioPalette` atlanıyor. OKLCH stüdyo paleti veya micro-grain açıkken vurgu rengi / yüksek kontrast değiştirildiğinde bu efektler geçici olarak sıfırlanıyor. |
| 3 | **Varsayılan vurgu sıfırlama tutarsızlığı** | `src/renderer/src/components/settings/theme/ThemePresetsCard.tsx:375` | Özel hex rengi sıfırlarken kanonik varsayılan olan `'cobalt'` yerine `'indigo'` değerine dönüyor. |
| 4 | **Dil ızgarası sütun uyumsuzluğu** | `src/renderer/src/components/settings/ThemeAppearanceSection.tsx:379` | `src/renderer/src/i18n/locales/` altında **8 dil** (`ar`, `de`, `en`, `es`, `fa`, `fr`, `he`, `tr`) bulunuyor; fakat ızgara `sm:grid-cols-5` kullandığı için **5 + 3 yetim satır** oluşuyor (`sm:grid-cols-4` olmalı). |

### 3.4 Sayısal Token Hijyeni Envanteri

| Kategori | Toplam Eşleşme | Dağılım ve En Yoğun Dosyalar |
| :--- | :---: | :--- |
| **`chrome-*` sınıfları** | **2.291** (181 dosya) | `text-chrome*`: 2.000 · `bg-chrome-*`: 158 (+ bare `bg-chrome`: 1; Wave 1 ilk geçişi: 147) · `border-chrome*`: 130 |
| **`tonal-*` / `--aether-tonal-*`** | **3.089** (172 dosya) | `bg-tonal-tile`: **601**, diğer 12 TW `tonal-*`: **0** · `var(--aether-tonal-indigo)`: 462, `teal-soft`: 249, `on-indigo`: 202, `surface-low`: 174 |
| **`accent` / `--aether-accent*`** | **651** (118 dosya) | `bg-accent-soft` (elle yazılmış CSS): 49 |
| **Border parçalanması** | **386** | `border-chrome*`: 130 vs `border-[var(--aether-border*)]`: 163 vs `border-[var(--aether-tonal-*)]`: 93 |
| **Ham Tailwind palet** | **26** (8 dosya) | `amber-400`, `rose-500/600` odaklı (`VaultEntryCard`: 10, `VaultNotesTab`: 5, `VisualTabSwitcher`: 2, `VaultCardsTab`: 2 vb.). `slate/zinc/indigo/purple/emerald`: **0** (çok temiz) |
| **Ham `white`/`black` alpha** | **48** (12 dosya) | `VaultCardsTab.tsx`: 29 (%60'ı tek dosyada) |
| **Ham Hex** *(theme/css/test hariç)* | **226** (39 dosya) | `readerTypes.ts`: 55, `SiteFavicon.tsx`: 31 (çoğu marka logosu), `ntpTypes.ts`: 24, `VaultCardsTab.tsx`: 18, `VaultEntryCard.tsx`: 9, `ProfileSwitcherPopover.tsx`: 8 |
| **Ham `rgba()`** *(theme/css/test hariç)* | **22** (6 dosya) | `readerTypes.ts`: 11, `ntpTypes.ts`: 6 |
| **`backdrop-blur`** | **0** | `blurEnabled: false` ilkesi %100 korunmuş |
| **Ham `shadow-[...]`** | **11** (5 dosya) | `Omnibox.tsx:388,389,396,397` (focus ring) + `ToggleSwitch.tsx` (3) |
| **Arbitrary `text-[Npx]`** | **1.981** | Standart Tailwind `text-*` sadece **10**! `text-[<=10px]`: **0**; `11px`: **986 (%49.8)**, `12px`: 518, `11.5px`: 217, `13px`: 93, `12.5px`: 71, `13.5px`: 29. En yoğun: `VaultPasskeysTab` (59), `TunnelPopover` (44), `AiPhase4Card` (44), `StartupUpdaterSection` (43), `VaultUnlockScreen` (43), `WorkCanvasPage` (38) |
| **Radius (`rounded-*`)** | **1.873** | `rounded-r-*`: 1.033 (**%67.6**), ham non-full/none: **496 (%32.4)** *(yüzdeler `1.529` non-full/non-none üzerinden; `1.033+496+341=1.870`, `rounded-none`: 1, kalan 2 yönlü radius)* (`rounded-lg`: 122, `rounded-xl`: 92, `rounded-[8px]`: 89, `rounded-md`: 80, `rounded-[6px]`: 46), `rounded-full`: 341 |
| **Z-index** | **92** | İsimli: `z-popover`: 9, `z-modal`: 7, `z-omnibox`: 5, `z-toast`: 3 · Ham: `z-10`: 24, `z-20`: 18, **`z-40`: 13 (`z-popover` ile çakışıyor!)**, `z-30`: 12 · `z-[...]`: **0** |

### 3.5 Primitive Benimsenmesi ve Çekirdek Tutarsızlıklar

| Primitive / Yardımcı Sınıf | Benimsenme | Karşılaştırma / Sürüklenme |
| :--- | :---: | :--- |
| `SettingsPrimitives` | 29 dosya | Kendi içinde radius sapması (`rounded-r-2xl` vs `rounded-xl`) |
| `AnchoredPopover` | 26 dosya | `rounded-2xl` (16px) — `ModalShell` `rounded-r-2xl` (18px) ile uyumsuz |
| `ToggleSwitch` | 24 dosya | `0` özel `role="switch"` (iyi); ancak `ControlCenterPopover` 12 yerde `aria-pressed` tile kullanıyor |
| `Checkbox` | 16 dosya | Tek native checkbox istisnası: `SyncTierCard.tsx` |
| `ModalShell` | 11 dosya | 9 ayrı katman özel `fixed inset-0` / `role="dialog"` yazıyor (`CommandPalette`, `VisualTabSwitcher`, `RegionCaptureOverlay`, `TabGroupContextMenu`, `TabContextMenu`, `BookmarksBar`, `NtpCustomizer`, `LockedSpaceGate`, `ReaderOverlay`) |
| `ToolbarPrimitives` | 10 dosya | 12 ham `rounded-*`, **0** `rounded-r-*` |
| **Ham `<button>` / `<input>` / `<select>`** | **1.037 / 190 / 35** | `.btn-ghost`: 120 (41) · `.aether-input`: 43 (18) · `.aether-badge`: 39 (15) · `.aether-btn-secondary`: 36 (18) · `.aether-btn-danger`: 12 (10) · **`.aether-btn-primary`: yalnızca 6 (3 dosya!)** |

### 3.6 Tema ve Kontrast Tablosu

| Tema / Katman | Metrik | Değer / Oran | WCAG Durumu |
| :--- | :--- | :---: | :--- |
| **11 tema baz tablosu** (`design-tokens.json`) | `text / bg` | **12.82 – 21.00 : 1** | AAA (çok güçlü) |
| **11 tema baz tablosu** | `text / surface` | **10.84 – 21.00 : 1** | AAA |
| **11 tema baz tablosu** | `textSecondary / surface` | **9.25 – 18.27 : 1** | AAA |
| **11 tema baz tablosu** | `textMuted / surface` | **6.73 – 16.23 : 1** | AA+ / AAA |
| **11 tema baz tablosu** | `dangerFg` / `successFg` (`surface`) | **6.47–14.19** / **5.48–15.60 : 1** | AA+ / AAA |
| **CSS `tonal-indigo` / `on-indigo`** (11 tema) | Düğme içi kontrast | **5.13 – 12.18 : 1** | AA+ |
| **`nord` teması** (`#5b8def` / `#2e3440`) | Ham `accent / surface` | **3.87 : 1** | **AA FAIL** (`--aether-accent-text: #94b8ff` metinde kurtarıyor) |
| **`ACCENT_PRESETS`** (9 preset'in 6'sında `lightHex` yok) | Beyaz `#ffffff` üzerinde | `amber` **2.15**, `cyan` **2.43**, `emerald` **2.54**, `sky` **2.77**, `rose` **3.67**, `violet` **4.23** | **AA FAIL** (renk seçici swatch ve ham `bg-accent` etkileniyor) |
| **`ACCENT_PRESETS`** koyu `#191c1f` üzerinde | `indigo` / `violet` | `indigo` **3.83** (`#0f172a` fg **4.00**), `violet` **4.04** (`#0f172a` fg **4.22**) | **AA FAIL** (runtime `computeAccessibleAccentText` metni düzeltse de baz swatch düşük) |

---

## 4. Görsel Modernlik ve Zanaatkârlık

### 4.1 Güçlü Zanaatkârlık Katmanları

- **Yerel değişken tipografi:** `src/renderer/src/assets/fonts/` altında `inter-latin-wght-normal.woff2` (48 KB), `inter-latin-ext` (74 KB — tam Türkçe karakter kapsamı), `jetbrains-mono-latin-wght` (40 KB) ve `jetbrains-mono-latin-ext` (15 KB) lisanslarıyla gömülüdür. Sıfır harici CDN (`font-src 'self'`), aktif OpenType özellikleri (`cv02`, `cv03`, `cv04`, `cv11`) ve sayısal hizalamada yaygın `tabular-nums` kullanımı üst düzey bir modernlik sunar.
- **Sıfır GPU israfı ve cutout disiplini:** `backdrop-blur`: **0**, `transition-all`: **0**, layout transition: **0**, `animate-bounce`/`animate-ping`: **0**. `.aether-pop-in` yalnızca opacity animasyonu kullanarak Win32 WebView2 cutout kaymasını önler. `.eco-reduced-motion`, `.aether-eco`, `.high-contrast`, `prefers-reduced-motion` ve `forced-colors` kuralları eksiksiz kurulmuştur.
- **Çift kutuplu monogram favicon & 8 dil RTL:** Favicon yüklenemeyen siteler için 8 tonlu dual-polarity monogram yedekleme sistemi ve `ar` / `fa` / `he` dilleri için tam CSS RTL mirroring (`ms-*`, `me-*`, `ps-*`, `pe-*`, `start/end`) gerçek ürün kalitesini kanıtlar.
- **İkonografi dengesi:** Yaygın AI klişesi olan `<Sparkles>` yalnızca **1** kez (`AiAssistantPanel.tsx:773`), `<Brain>` **1** kez, `<Crown>`/`<Rocket>`/`<Gem>`/`<Award>`/`<Trophy>`/`<Orbit>`/`<Wand>` **0** kez kullanılmıştır.

### 4.2 Zanaatkârlığı Aşağı Çeken Detaylar

- **Tipografik düzleşme:** `1.981` arbitrary `text-[Npx]` değerinin neredeyse yarısı (`986`, %49.8) `11px` seviyesine yığılmış (`11.5px`: 217 ile birlikte toplam **1.203** mikro-etiket). `<=10.5px` olmaması bir artı olsa da hiyerarşi `11px` tavanında sıkışıyor.
- **Kenarlık / radius lehçe kayması:** `rounded-r-*` (1.033) yanında 496 ham radius kullanılması, köşe dili tutarlılığını bozuyor (`AnchoredPopover` `16px`, `ModalShell` `18px`, `GlassDrawer` `12px`, `TunnelPopover` badge `6px`).
- **İkon aşırı kullanımı (yan eksende):** `<Sparkles>` yerine `<Bot>` (**22**), `<Wand2>` (**13**), `<Cpu>` (**11**) ve `<Flame>` (**9** — hem veri yakma hem performans!) yoğunluğu göze çarpıyor.
- **Hareket tokenı kopukluğu:** `index.css:144-148` hareket tokenları tanımlı olmasına rağmen TS/TSX bileşenlerinde `0` kez referans veriliyor; `animate-pulse` ise 13 eşleşme/9 dosyada (çoğu skeleton/imleç, ~4 gerçek nabız noktası) yer alıyor.

### 4.3 2026 Benchmark Kıyaslama Matrisi

| Kriter | Aether Browser | Arc / Dia | Zen Browser | Safari Sequoia | Linear / Raycast |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Kroma & Efekt Disiplini** | **Çok iyi** (0 blur, sakin koyu grafit) | Renkli space wash; Dia daha sade | Minimal, kullanıcı odaklı | Native vibrancy cam | Kusursuz tonal disiplin |
| **Bento / Dashboard Şablonu** | **Yüksek** (NTP, Perf, Work, Vault) | Düşük (içerik odaklı) | Çok düşük | Yok | Sıfır; yüksek bilgi yoğunluğu |
| **Chip / Pill Yoğunluğu** | AI panelinde aşırı (9–12 pill) | Düşük | Düşük | Çok düşük | Kontrollü, klavye öncelikli |
| **İsimlendirme Sadeliği** | Hibrit ve şişirilmiş (`Aura/Zen/Pilot/Boost/Glance`) | Kısa, doğal ("Spaces", "Little Arc") | Sade ("Mods", "Compact") | Klasik, sıfır jargon | Teknik ve yalın |
| **Özgün İmza / Karakter** | **Gelişmekte** (inset frame + yerel font güçlü, iç sayfalar şablon) | Güçlü (tipografik + mekânsal imza) | Güçlü (Firefox + Arc minimalizmi) | Güçlü (OS native bütünlük) | Sektör standardı |

---

## 5. Kullanıcı Deneyimi (UX), Bilgi Mimarisi ve Ergonomi

### 5.1 Üçlü Kimlik Çatışması

Varsayılan ekran görüntüsünde üç farklı ürün paradigması aynı anda rekabet ediyor:
1. **Arc / Zen tarzı** sol dikey çalışma alanı + Hızlı Erişim ızgarası + yuvarlatılmış WebView sahnesi (`VerticalTabBar.tsx`),
2. **Opera / Edge tarzı** sağ `44px` yardımcı ikon rayı (`Sidebar.tsx:740`, kod yorumunda açıkça `Opera-grade Sidebar Utility Rail` yazılı),
3. **SaaS uygulaması tarzı** üst segmented switch (`Aktif Sayfa | Sekme Yönetimi`, `AuraCaptionBar.tsx:94-126`) + etiketli `Kontrol Merkezi` pill'i.

Sonuç: Kullanıcı "dikkat dağıtmayan minimal dikey tarayıcı" mı yoksa "tüm araçları görünür power-user kokpiti" mi kullandığını anlayamıyor; iki paradigma da birbirinin ekran alanını ve odak sakinliğini törpülüyor.

### 5.2 Mükerrerlik Haritası (Aynı Özelliğe 3–5+ Erişim Noktası)

| Özellik | Sol Dikey Çubuk | Üst Çubuk / Kontrol Merkezi | Sağ Ray (`Sidebar.tsx`) | Diğer (Menü / Kısayol) | Toplam |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **Sekme Yönetimi / Arama** | Üst `Ara` + `AÇIK SEKMELER` | `Sekme Yönetimi` pill (`AuraCaptionBar.tsx:113`) | — | `BrowserMenu`, `Ctrl+Shift+A`, `Ctrl+Shift+Y` | **5+** |
| **Uyutma / Performans (Eco)** | Alt footer `Boştakileri Uyut 1` | `ControlCenter` Eco satırı | `Performans İzleyici` | `VisualTabSwitcher`, `Ctrl+Shift+E` | **5** |
| **Ayarlar** | Alt footer dişli | — | Alt dişli | `BrowserMenu`, `Ctrl+,` | **4+** |
| **Kalkan / Engellenen** | Alt footer `[kalkan] 49` | `ControlCenter` satırı (omnibox'ta gizli) | — | `Ctrl+Shift+?` / Palet | **3+** |
| **Parola Kasası (Vault)** | — | `ControlCenter` Kasa satırı | `KeyRound` ikonu | Menü / Palet | **3+** |
| **AI / Notlar / Okuma Listesi** | — | — | 3 ikon | `BrowserMenu`, `Ctrl+B` (sabit AI) | **3** |
| **Yer İmleri / Geçmiş / İndirmeler** | — | Koşullu İndirme / BookmarksBar | 3 ikon | `BrowserMenu`, `Ctrl+Shift+O/H/J` | **3+** |

### 5.3 Somut Ergonomi Bug'ları ve Fitts Yasası İhlalleri

- **`Ctrl+Shift+A` tooltip / aksiyon çelişkisi (somut bug):** `src/renderer/src/components/chrome/vertical-tabs/VerticalNavButtons.tsx:105-111` satırlarındaki `Ara` butonu tooltip olarak `tabs.filterTabs (Ctrl+Shift+A)` gösterip **`onToggleFilter`** (satır içi filtre) çalıştırıyor; oysa klavyede `Ctrl+Shift+A` (`tab-search` popover) açıyor. Çubuk daraltıldığında (`VerticalNavButtons.tsx:155-160`, `title` `:160`) aynı kısayol gerçekten `tab-search` popover'ını açıyor.
- **`Ctrl+B` hafızasızlığı:** Klavye kısayolu son kullanılan yan paneli (Notlar / Okuma Listesi / AI) hatırlamak yerine her zaman sabit `'ai'` panelini açıyor.
- **Fitts Yasası ihlalleri:**
  - Çerçeveli pencerede `WindowControls` sağ üst köşeden **8px içeride** kalıyor (ekran köşesine savurarak kapatma refleksi kırılıyor).
  - `VerticalQuickLinks` ve `VerticalTodayArchive` aksiyon butonları **`w-5 h-5` (20×20px)**, sekme/öğe silme `X` butonu **`w-4 h-4` (16×16px)** — WCAG 2.2 AA `24×24px` minimum hedef boyutunun altında.
  - `VerticalTabBar` sürükleme/boyutlandırma tutamacı **`6px`** kalınlığında.
- **Pozitif klavye temeli:** `CommandPalette` (`Ctrl+K`, önekler: `!`, `#`, `/`, `@`, `>`, `?`), roving `tabIndex`, ok tuşları, `Escape` katman zinciri ve klavyeyle boyutlandırılabilir ayraçlar ergonomik açıdan sağlam.

### 5.4 Türkçe Microcopy ve Kısaltma Analizi

- **Doğal / iyi:** `Kişisel`, `Boştakileri Uyut`, `Kontrol Merkezi`, `Yeni Sekme`, `Hızlı Erişim`.
- **Sorunlu / belirsiz:**
  - Sol alttaki **`49`** rozeti bağlamsız (en azından `49 eng.` veya net ikon-etiket hiyerarşisi gerekir).
  - **`Aktif Sayfa` ↔ `Sekme Yönetimi`** ikilisi gerçek işlevi ("Sayfa Görünümü" vs "Sekme Panosu") maskeliyor.
  - **Hibrit İngilizce-Türkçe karışımı:** `Dikey (Aura)`, `Spatial Üretkenlik`, `Nebula Ağı`, `Pilot (Ajansal Stüdyo)`, `Site Yükseltmeleri (Boost)`, `Glance Önizleme`, `Aether Work, Pure Modda duraklatıldı`, `Assist / Pilot`.

### 5.5 Native Rust Chrome (`crates/aether-chrome-gpui`) Durumu

`crates/aether-chrome-gpui` ayrı bir `gpui` (DX11 / DirectWrite) binary'si olarak depoda yer alıyor; **ancak üretim uygulaması `crates/aether-app/Cargo.toml` bu crate'e hiç bağımlı değil.** Üretimde yalnızca `aether-shell-native` (`Cargo.toml:22`) üzerinden DWM compositor, hit-test ve WebView2 cutout geometrisi yönetiliyor. Ekranda görülen tüm arayüz React/Tailwind renderer tarafından çiziliyor. Yol haritasındaki iyileştirmeler bu nedenle doğrudan `src/renderer/src/` üzerine odaklanmalıdır.

---

## 6. Tasarım Bütünlüğü — Yüzeyler Arası Tutarlılık Matrisi

*(Kapsam: `pages/`, `panels/`, `popovers/`, `workspace/` — **76 dosya / 29.866 satır**; ayrıca yardımcı overlay'ler **+5 dosya / 1.429 satır** = toplam **81 dosya / 31.295 satır**.)*

### 6.1 Grup Bazlı Token / Stil Dağılımı

| Grup | Dosya | Satır | `chrome-*` | `tonal-*` | `--aether-tonal-*` | Ham Palet / W-B / Hex | `rounded-r-*` / Std / `full` | `btn-*` / `aether-btn-*` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `pages/` (üst) | 12 | 6.363 | 187 | 30 | 205 | 0 / 0 / 0 | 96 / 15 / 32 | 13 |
| `pages/vault/` | 10 | 4.092 | 252 | 107 | 212 | **9 / 14 / 22** | 202 / 0 / 8 | 0 |
| `pages/newtab/` | 9 | 2.538 | 113 | 27 | 80 | 0 / 3 / 5 | 55 / 3 / 11 | 6 |
| `pages/performance/` | 4 | 1.007 | 45 | 11 | 43 | 0 / 0 / 0 | 16 / 0 / 8 | 0 |
| `pages/settings/` | 5 | 840 | 23 | 11 | 30 | 0 / 0 / 0 | 13 / 1 / 6 | 0 |
| `pages/bookmarks/` | 4 | 648 | 37 | 4 | 21 | 0 / 0 / 0 | 21 / 1 / 1 | 4 |
| `panels/` (üst) | 4 | 2.788 | 99 | 27 | 86 | 0 / 0 / 0 | 36 / 6 / 15 | 1 |
| `panels/ai/` | 10 | 2.843 | 119 | 39 | 131 | 0 / 0 / 0 | 16 / 2 / 21 | 2 |
| `popovers/` + `workspace/` | 18 | 8.747 | 239 | 69 | 318 | 0 / 0 / **12** | 132 / 22 / 24 | 63 |
| **Ara Toplam (Yüzeyler)** | **76** | **29.866** | — | — | — | — | — | — |
| Overlay'ler *(ayrı)* | 5 | 1.429 | 38 | 13 | 81 | 0 / 0 / 3 | 18 / **21** / 12 | 3 |

*Ana kabuk referansı:* `Sidebar.tsx` tonal dönemde (`rounded-r-xl`), ancak aynı penceredeki **`VerticalTabBar.tsx:360`** hâlâ eski `chrome-*` / `rounded-xl border border-chrome` döneminde!

### 6.2 Aynı Uygulamada Yaşayan 4 Görsel Dönem / Lehçe

1. **Dönem A — Eski `chrome-*` / standart radius:** `VerticalTabBar.tsx:360`, `GlanceOverlay.tsx` (`rounded-xl border-dashed`, `rounded-2xl`), `ShellBanners.tsx` (0 `rounded-r-*`).
2. **Dönem B — Kenarlıksız "Calm Studio Tonal" (ana akım):** `PerformancePage`, `BookmarksPage`, `HistoryPage`, `DownloadsPage`, `ExtensionsPage`, `ErrorPage`, `NewTabPage` (`bg-[var(--aether-tonal-surface-lowest)]` + `rounded-r-2xl bg-[var(--aether-tonal-surface-low)]` + `font-display 22px`).
3. **Dönem C — Kenarlıklı "SaaS / Araştırma Konsolu":** `WorkCanvasPage.tsx` (her kartta `1px border-[var(--aether-border)]`, `font-display` yok, muted `font-sans` uppercase başlıklar) ve `VaultHeader.tsx:174-179` (`z-40` `div` `:178`, kendi `border divide-y` dropdown'ı).
4. **Dönem D — WinUI-3 / Özel Temalı İzole Yüzeyler:** `SettingsPage.tsx` (244px sol ray, 3px indigo bar, `max-w-[740px]`, sayfa `h1` yok), `VaultCardsTab.tsx` (skeuomorphic kart gradyanları, `rose-600`, `white/15`, SVG çip), `ReaderOverlay.tsx` (bilinçli/haklı ayrışma: kendi `--reader-*` temaları).

### 6.3 17 Yüzeylik Tutarlılık Matrisi

| Yüzey | Konteyner / Padding | Başlık / İkon Kutusu | Kart / Kenarlık / Radius | Buton / Filtre / Kontrol Dili | Boş Durum ve Yoğunluk |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`NewTabPage`** | `max-w-5xl` | `font-display 28–34px` (özelde ortalı `22–26px`) | `rounded-r-2xl` tonal, kenarlıksız | Inline indigo + `rounded-r-md`; `QuickDialGrid` hex + `border-white/20` | Sakin bento + `NtpCustomizer` `bg-black/35` |
| **`SettingsPage`** | `max-w-[740px]`, `px-6 py-6 sm:p-8` | Sayfa `h1` yok; sol rayda `15px` + `w-8 h-8` | `bg-tonal-tile` + 3px indigo bar | `SettingsPrimitives` (tek kullanan sayfa) | Orta yoğunluk, WinUI-3 hissi |
| **`VaultPage`** | `max-w-[1380px]`, `p-5 sm:p-7` | `20px font-semibold` (no `font-display`), `w-9 h-9` (`VaultHeader.tsx:117-121`) | 3-pane tonal; **`VaultHeader:174-179` özel `z-40` border menü**; `VaultCardsTab` gradyan | `0 btn-*`; `amber-400` sızıntısı; `VaultPasskeysTab` `#f87171` | Yüksek yoğunluk, parola yöneticisi |
| **`PerformancePage`** | `max-w-5xl`, `p-8` | `font-display 22px`, `w-9 h-9` | `rounded-r-2xl` kenarlıksız tonal | `ToggleSwitch` + inline indigo | Yüksek yoğunluk (dashboard + task mgr) |
| **`WorkCanvasPage`** | `max-w-[1380px]`, `p-5 sm:p-7` | `20px font-bold` (no `font-display`), `w-10 h-10` | **Kenarlıklı `border-[var(--aether-border)]` kartlar** | `Checkbox`, `aether-btn-danger`, inline indigo | Çok yoğun, SaaS konsolu |
| **`BookmarksPage`** | `max-w-5xl`, `p-6 sm:p-8` | `font-display 22px`, `w-9 h-9`, `rounded-full` sayaç | `rounded-r-2xl` tonal + sol klasör rayı | **`aether-btn-primary` kullanan 2 sayfadan biri** (`BookmarksPage.tsx:411,564`, `BookmarkForm.tsx:89,122` ve `NewTabPage` içi `QuickDialGrid.tsx:386,466` — toplam 6 kullanım / 3 dosya), `Checkbox` | Orta; `w-11 h-11 rounded-r-lg` boş durum |
| **`HistoryPage`** | `max-w-4xl`, `p-6 sm:p-8` | `font-display 22px`, `w-9 h-9`, `rounded-full` sayaç | `rounded-r-2xl` / `rounded-r-lg` kenarlıksız | **Aktif filtre pill `teal-soft`**; inline danger | Orta; `w-11 h-11 rounded-r-lg` boş durum |
| **`DownloadsPage`** | `max-w-4xl`, `p-6 sm:p-8` | `font-display 22px`, `w-9 h-9`, `rounded-full` aktif rozet | `rounded-r-2xl` tonal + `ModalShell` | **Aktif filtre pill `indigo`**; inline danger & indigo | Orta; `w-11 h-11 rounded-r-lg` boş durum |
| **`ExtensionsPage`** | `max-w-4xl`, `px-6 py-7` | `font-display 22px`, **`w-10 h-10`** | `rounded-r-2xl` kenarlıksız tonal | `ToggleSwitch`, `aether-btn-danger`; **İngilizce metin kaçağı (`:120-130, 493-500`)** | Orta; `w-11 h-11 rounded-r-lg` boş durum |
| **`ErrorPage`** | `max-w-xl`, ortalı | `font-display xl–2xl`, **`w-14 h-14`** | `rounded-r-2xl` tonal + `ModalShell` | Inline indigo + inline danger; modal içi `rounded-xl` | Düşük-orta, sakin |
| **`ProfilesPageView`** | Popover'dan devşirilmiş | — | **`rounded-2xl` + `shadow-bento`** (`rounded-r-2xl` değil) | Hex avatar paleti | Orta |
| **`AiAssistantPanel`** | Sağ yan panel | `13px`, `w-7 h-7` + **5–6 satırlık mega-header** | `bg-[var(--aether-tonal-surface-low)]` | **`rounded-full` segmented (`:780`)** + 9–12 chip yığını + sabit İngilizce (`Assist`/`Pilot`/`Aether Work`) | **Aşırı yoğun**; `w-11 h-11 rounded-r-xl` boş durum |
| **`QuickNotesPanel`** | Sağ yan panel | `13px`, `w-7 h-7`, tek satır sakin başlık | `bg-tonal-tile` + `rounded-r-lg` | **`rounded-r-md` / `rounded-[8px]`** segmented; `0 btn-*` | Dengeli |
| **`ReadingListPanel`** | Sağ yan panel | `13px`, `w-7 h-7`, tek satır sakin başlık | `bg-tonal-tile` + `rounded-r-lg` | **`rounded-r-lg` / `rounded-[9px]`** segmented; `0 btn-*` | Dengeli; `w-11 h-11 rounded-r-xl` boş durum |
| **`OnboardingModal`** | `ModalShell` | — | Karma radius (15 `rounded-r-*` / 9 std / 12 `full`) | Tema önizlemelerinde 3 ham hex | Orta |
| **`GlanceOverlay`** | `ModalShell max-w-3xl` | `w-7 h-7 rounded-r-md` | **`rounded-xl border-dashed`**, `rounded-2xl` | `btn-ghost` + inline indigo | Düşük; eski radius lehçesi |
| **`ToastContainer` / `ShellBanners`** | Sabit overlay / üst şerit | — | Toast `rounded-r-xl`; Banner 0 `rounded-r-*` | Inline indigo vs `aether-btn-danger` | Sade |

### 6.4 Popover Ailesi İç Tutarlılık Analizi

- **Güçlü nokta:** `components/popovers/` içindeki **12/12** popover (`BrowserMenu`, `ControlCenter`, `Downloads`, `Eco`, `MediaHub`, `Password`, `ProfileSwitcher`, `Screenshot`, `Shield`, `SiteInfo`, `Tunnel`, `Workspace`) ve dıştaki **4/4** popover (`Boost`, `FocusTimer`, `TabSearch`, `Translate`) `AnchoredPopover` kullanıyor. Tek istisna **`VaultHeader.tsx:174-179`** (`z-40` `div` `:178`, `border divide-y` el yapımı menü).
- **8 farklı genişlik:** `320px` (`BrowserMenu`, `ProfileSwitcher`) · `336px` (`Boost`) · `348px` (`MediaHub`, `Screenshot`, `SiteInfo`, `FocusTimer`) · `356px` (`ControlCenter`, `Eco`, `Password`, `Shield`, `Tunnel`) · `368px` (`Translate`) · `376px` (`Downloads`) · `384px` (`TabSearch`) · `388px` (`Workspace`).
- **Padding:** `p-3` (`BrowserMenu`), `p-3.5` (8 popover), `px-4 py-3` (`Password`).
- **3 başlık ikonu kalıbı:** İkonsuz (`BrowserMenu`) · `w-7 h-7 rounded-r-md` sabit `teal-soft` (8 popover) · `w-8 h-8 rounded-r-md` duruma göre renkli (`Shield`, `SiteInfo`, `Tunnel`).
- **3 toggle mekanizması:** `<ToggleSwitch>` (`Shield`: 3, `SiteInfo`: 1, `Tunnel`: 3) · `<Checkbox>` + `aria-pressed` (`Eco`: 2+2) · yalnızca `aria-pressed` tile (`ControlCenter`: 12 kontrol, 0 `ToggleSwitch`).
- **Badge / boş durum / renk kaçağı:** `TunnelPopover` `rounded-[6px]` vs `DownloadsPopover` `aether-badge`. `DownloadsPopover` ve `MediaHubPopover` boş durum kutuları `w-10 h-10 rounded-2xl`. En keskin renk kaçağı: **`src/renderer/src/components/popovers/ShieldPopover.tsx:239`** satırındaki ham `bg-[#dc2626] ... hover:bg-[#b91c1c] text-white` (`--aether-danger-*` yerine).

### 6.5 Sabit İngilizce Metin Kaçakları

`work.*`, `rag.*`, `skills.*`, `vault.settingsMenu` ve `controlCenter.layoutIsland` anahtarları `src/renderer/src/i18n/locales/tr.ts` içinde mevcuttur; gerçek sabit İngilizce kaçakları şu iki dosyada doğrulanmıştır:
- **`src/renderer/src/components/pages/ExtensionsPage.tsx:120-130, 493-500`:** `"Pin to Toolbar"`, `"Pinned"`, `"Unpin from Toolbar"` ve tüm `"WebView2 MV3 Runtime Notice"` paragrafı doğrudan İngilizce.
- **`src/renderer/src/components/panels/AiAssistantPanel.tsx:780-785, 809, 820`:** `"Assist"`, `"Pilot"` segmented butonları ve `"Aether Work comparison across open tabs: ..."` istemi doğrudan İngilizce.

### 6.6 "Başka Uygulamaya Geçmişim" Dedirten 7 Kırılma Noktası

1. **`Settings` → `Vault`:** Dar WinUI-3 ayar sütunundan (`740px`, 3px indigo bar) `1380px` 3-paneli parola yöneticisine, skeuomorphic gradyanlı kartlara (`VaultCardsTab`) ve özel `VaultHeader:174-179` menüsüne ani sıçrama.
2. **`Vault` → `NewTabPage`:** Operasyonel tablodan `28–34px` editorial bento stüdyo sayfasına sert tipografi ve ölçek geçişi (`QuickDialGrid` hex/`border-white/20` kontrastı kopuk).
3. **`NewTabPage` → `AiAssistantPanel`:** Ferah yeni sekmenin yanında tek tıkla açılan 5–6 satırlık mega-header, 9–12 chip yığını ve sabit İngilizce `Assist/Pilot` duvarı.
4. **`Bookmarks / History / Downloads` → `WorkCanvasPage`:** Kenarlıksız tonal listelerden her kartın `1px border` içine alındığı, `font-display`'siz bir SaaS araştırma konsoluna geçiş.
5. **`Bookmarks / History / Downloads` → `ExtensionsPage`:** Türkçe arayüzün ortasında `Pin to Toolbar` / `WebView2 MV3 Runtime Notice` İngilizce bloklarının çıkması.
6. **Sol Dikey Çubuk → Sağ Ray / Popover:** Eski `chrome-*` / `rounded-xl` sol raydan tonal `AnchoredPopover`'a (`rounded-2xl`) geçiş; ayrıca `Downloads` (`indigo`) vs `History` (`teal-soft`) filtre pill rengi ve `Shield` (`ToggleSwitch`) vs `ControlCenter` (`aria-pressed` tile) kontrol çelişkisi.
7. **Standart Modal → `GlanceOverlay`:** `rounded-r-*` sisteminden `rounded-xl border-dashed` ve `rounded-2xl` çerçeveye düşüş.

---

## 7. "AI Slop" Adli Denetimi

*(Kapsam: **289** UI dosyası / **215** `.tsx`; `i18n/locales/`, `services/previewFallback/`, `__tests__/` hariç.)*

**Temel Ayrım:** Aether Browser'ı adil değerlendirmek için iki slop sınıfını ayırmak şart:
- **Efekt slop'u — ~8 / 10 temiz:** Neon glow, `backdrop-blur` yığını, `transition-all`, `<Sparkles>` enflasyonu ve mor-pembe buton gradyanları fiilen yok.
- **Yapısal / şablon slop'u — ~5 / 10 belirgin:** Bento-KPI yığılması, SaaS pricing-card klonu, AI panelinde chip soup, kart içinde kart derinlikleri, 69 mekanik `uppercase tracking-wider` micro-header ve şişirilmiş hibrit isimlendirme özgün bir tarayıcı kimliğini gölgeliyor.

### 7.1 Sayısal Klişe Envanteri

| Klişe | Eşleşme / Dosya | En Yoğun Dosyalar ve Adli Not |
| :--- | :---: | :--- |
| **`bg-gradient-`** (Tailwind) | **5 / 1** | Yalnızca `VaultCardsTab.tsx` (sanal kredi kartı yüzeyleri). Buton/başlık gradyanı **yok**. |
| **CSS `linear/radial/conic-gradient(`** | **26 / 8** | Çoğu swatch/hue picker/tab fade. **İstisna:** `ntpTypes.ts` klasik 3-radial mor-pembe/turuncu mesh ("Nebula Ağı"). |
| **`shadow-[0_0_`** | **7 / 4** | 5'i neon değil focus ring (`Omnibox.tsx:388,389,396,397` vb.); 2'si drag-drop çizgisi (`shadow-[0_0_8px_var(--aether-accent)]`). |
| **`backdrop-blur-` / `backdrop-filter`** | **0 / 0** | Yalnızca `none` kapatma kuralları. 120Hz/GPU hijyeni mükemmel. |
| **`animate-bounce` / `animate-ping` / `transition-all`** | **0 / 0** | Tamamen sıfır. |
| **`animate-pulse`** | **13 / 9** | 3 kapatma kuralı (`index.css`), kalanların çoğu skeleton/cursor; ~4 gerçek nabız noktası (Tor, tünel, telemetri). |
| **Klişe Lucide ikonları** | **75** *(meşru `<Star>`: 11 dahil)* | `<Bot>`: **22** · `<Wand2>`: **13** · `<Cpu>`: **11** · `<Flame>`: **9** · `<Zap>`: **7** · **`<Sparkles>`: 1** (`AiAssistantPanel.tsx:773`) · **`<Brain>`: 1** · `<Crown>/<Rocket>/<Gem>/<Award>/<Trophy>/<Orbit>/<Wand>`: **0** |
| **`rounded-full` chip/pill adayı** | **341** toplam / **170** pill adayı | **`AiAssistantPanel.tsx`: 12** (`:778-866`) · `SplitViewBar`: 9 · `WorkCanvasPage`: 7 · `TunnelPrivacyCard`: 7 · `VaultUnlockScreen`: 7 · `AiPhase4Card`: 7 · `HistoryPage`: 6 |
| **Mikro-font (`<=10.5px` vs `11px`)** | **0** / **986** (`11px`) + **217** (`11.5px`) | 162 dosyada `text-[11px]`, 77 dosyada `text-[11.5px]`. `<=10.5px` olmaması artı ama üst tavan aşırı kalabalık. |

### 7.2 Yapısal Şablon Slop'u Kanıtları

- **Bento-grid & SaaS KPI stat-card yığılması (`394` eşleşme):** `NtpBentoGrid.tsx` tek başına **71** eşleşme içeriyor (`FocusTimerCard`, `DailyBriefCard`, `QuickTasksCard` + privacy + continue — yeni sekmeden çok Notion panosu). `LiveMetricsSummary.tsx` tek görünümde **7** stat kartı (`4 MetricCard` + `3 GPU telemetry`) sunuyor.
- **SaaS pricing-card klonu:** `VaultUnlockScreen.tsx` ilk kurulumda `ring-2 ring-[var(--aether-tonal-indigo)]` vurgulu 3 sütunlu fiyatlandırma kartı düzenini ve `AES-256-GCM · scrypt` hero rozetini birebir kopyalıyor.
- **İç içe kart-içinde-kart derinliği (17 bileşende `>=2`):** `VaultUnlockScreen.tsx` (**Derinlik 3, 11 iç içe kart**), `OnboardingModal.tsx` (**D3, 8**), `ErrorPage.tsx` (**D3, 5**), `StudioLayoutButton.tsx` (**D3, 5**), `NtpBentoGrid.tsx` (**D2, 8**), `VaultEntryDetail.tsx` (**D2, 8**), `LiveMetricsSummary.tsx` (**D2, 5**).
- **Mekanik `uppercase tracking-wider` micro-header (`69` eşleşme / `38` dosya):** Neredeyse her dahili sayfa aynı şablonu kopyalıyor: `font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]`. En yoğunlar: `WorkCanvasPage` (**8**), `VaultEntryDetail` (**8**), `VaultCardsTab` (**4**), `LiveMetricsSummary` (**3**), `NtpBentoGrid` (**3**), `NtpCustomizer` (**3**), `OnboardingModal` (**3**), `GlassDrawer` (**3**), `AiModelSwitcher` (**3**).
- **Şişirilmiş hibrit isimlendirme frekansları (`en.ts` değer dizgileri):** `Vault` (**38**), `AI` (**25**), `Shield` (**16**), `Work` (**16**), `Pilot` (**14**), `Eco` (**11**), `Canvas` (**8**), `Expedition` (**8**), `Island` (**6**), `Studio` (**6**), `Zen` (**5**), `Spatial` (**5**), `Glance` (**4**), `Boost` (**2**), `Aura` (**2**), `Ultra-Eco` (**1**), `Smart` (**1**).

### 7.3 Korunması Gereken Anti-Slop Güçlü Yönler

1. Sıfır `backdrop-blur`, sıfır `transition-all`, sıfır bounce/ping, opacity-only popover girişi (Win32 cutout hijyeni).
2. Yerel `Inter Variable` + `JetBrains Mono Variable` ve sıfır harici font CDN'i.
3. Ana kabukta neon glow ve gradyan kirliliğinin bulunmaması; sakin koyu grafit yüzey (`#111416` / `#14171a` / `#191c1f`).
4. Gerçek `high-contrast` AAA temaları, 8-tonlu monogram faviconlar ve 8 dil RTL mirroring.

### 7.4 Yüzey Bazlı AI Slop Risk Haritası (Temiz → Şablon)

1. **Seviye 1 — En Temiz (Native Craft):** Ana Kabuk (`AuraCaptionBar`, `VerticalTabBar`, `HorizontalTabStrip`) — sıfır gradyan/blur, düşük kroma, sakin sekme hiyerarşisi.
2. **Seviye 2 — Temiz / İşlevsel:** `BookmarksPage`, `DownloadsPage`, `HistoryPage`, `ExtensionsPage`, `ReaderOverlay` — sade liste düzeni; tek tekrar mekanik teal uppercase başlıklar.
3. **Seviye 3 — Orta Risk (Hafif SaaS Paneli):** `SettingsPage`, `ControlCenterPopover`, `ShieldPopover`, `EcoPopover`, `TunnelPopover` (`TunnelPrivacyCard` 7 pill + pulse nokta), `BoostPopover`.
4. **Seviye 4 — Orta-Yüksek Risk (Bento / Dashboard):** `NewTabPage` / `NtpBentoGrid.tsx` (71 eşleşme, 8 iç içe kart, `ntpTypes.ts` mesh backdrop) ve `PerformancePage` / `LiveMetricsSummary.tsx` (7 KPI/telemetry kartı).
5. **Seviye 5 — Yüksek Risk (Şablon / Chip Soup):** `VaultUnlockScreen.tsx` (pricing-card klonu, D3/11 iç içe kart, `Zap`, 7 pill), `VaultCardsTab.tsx`, `VaultEntryDetail.tsx` (8 uppercase header, 8 iç içe kart), `WorkCanvasPage.tsx` (8 uppercase header, 7 pill, 25 border) ve **`AiAssistantPanel.tsx`** (tek başlıkta 12 pill adayı + `<Sparkles>` + `<Brain>` + `<Bot>` aynı bileşende).

---

## 8. Önceliklendirilmiş İyileştirme Yol Haritası (P0 / P1 / P2)

### P0 — Acil Bug'lar, UX Kırılmaları ve En Yüksek Kaldıraçlı Temizlikler (1–2 Hafta)

| Sorun | Hedef Dosya / Bileşen | Somut Tasarım / Kod Değişikliği | Beklenen Etki |
| :--- | :--- | :--- | :--- |
| **`--mod-radius` sessizce bozuk** | `src/renderer/src/components/settings/ThemeAppearanceSection.tsx:81`, `src/renderer/src/components/settings/theme/ModsManagerCard.tsx:127`, `src/renderer/src/index.css:166` | Varsayılan/placeholder anahtarını `--mod-radius-scale` (birimsiz çarpan, ör. `1.15`) ile eşitle veya CSS'te `--mod-radius` alias desteği ekle; ölü `--mod-*` kancalarını temizle veya bağla. | Kullanıcı modları öngörülebilir çalışır. |
| **`applyThemeToDocument()` 5 argümanla efektleri sıfırlıyor** | `src/renderer/src/components/settings/ThemeAppearanceSection.tsx:174,182,207,211,226`, `ThemePresetsCard.tsx:154,162` | Çağrıları nesne parametresine (`ApplyThemeOptions`) çevirip `workspaceTintHex`, `isPrivateMode`, `micaBackdrop`, `studioPalette` değerlerini koru. | OKLCH palet ve grain vurgu değişiminde kaybolmaz. |
| **Varsayılan vurgu `'indigo'` vs `'cobalt'` & dil ızgarası 5+3** | `ThemePresetsCard.tsx:375`, `ThemeAppearanceSection.tsx:379` | Sıfırlama değerini `'cobalt'` yap; 8 dil ızgarasını `sm:grid-cols-5` → `sm:grid-cols-4` (2×4 dengeli) olarak güncelle. | Ayarlar sayfasında tutarlılık ve görsel denge sağlanır. |
| **`Ctrl+Shift+A` tooltip/aksiyon çelişkisi & `Ctrl+B` sabit AI** | `src/renderer/src/components/chrome/vertical-tabs/VerticalNavButtons.tsx:105-111`, `ShellShortcutController.tsx` | Tooltip/kısayol etiketini gerçek aksiyona (`onToggleFilter` vs `tab-search`) eşitle; `Ctrl+B` kısayolunun son açılan yan paneli hatırlamasını sağla. | Klavye güvenilirliği ve kas hafızası düzelir. |
| **3 taraflı kabuk ve 320px/680px piksel kaybı** | `src/renderer/src/components/Sidebar.tsx:740-745`, `AuraCaptionBar.tsx:94-128`, `Omnibox.tsx:369` | Sağ ikon rayını varsayılan **gizli/on-demand** yap (yalnızca AI/Not/Okuma paneli açıkken göster); `Aktif Sayfa` / `Sekme Yönetimi` segmented switch'i tek ikonlu `Sekme Panosu` düğmesine indir; `captionInline` omnibox'ı `max-w-[460px]` → `max-w-[720px]` ortalanmış esnek genişliğe çek ve bekleme modunda kalkan sayısını göster. | ~660px boş şerit kapanır, 1280px ekranda içerik alanı belirgin büyür, 3'lü kimlik çatışması çözülür. |
| **Footer sıkışıklığı, bağlamsız `49`, zayıf aktif sekme & 3 `Ayarlar` sekmesi** | `VerticalRailFooter.tsx:110-180`, `TabItem`, `useVerticalTabListState` | Footer'ı sadeleştir (`49` → erişilebilir `49 eng.` etiketi veya ikon-altı/aria netliği; gereksiz dişli mükerrerliği kaldır); aktif sekme yüzey/kenar kontrastını artır (sol `2–3px` vurgu şeridi + belirgin yüzey kademesi); `aether://settings` gibi tekil dahili sayfalarda mevcut sekmeye odaklan (tekilleştirme). | Sol ray okunaklılığı ve günlük sekme yönetimi hızlanır. |
| **Fitts Yasası ve hedef boyutları + `#dc2626` + İngilizce kaçakları** | `AuraCaptionBar.tsx:130`, `VerticalQuickLinks`, `VerticalTodayArchive`, `ShieldPopover.tsx:239`, `ExtensionsPage.tsx:120-130,493-500`, `AiAssistantPanel.tsx:780-820` | Çerçeveli modda `WindowControls` sağ/üst boşluğunu minimize et ve çizgi kontrastını artır; `20px/16px` aksiyon hedeflerini en az `24×24px` yap; `ShieldPopover:239` `#dc2626` → `--aether-danger-*`; sabit İngilizce bloklarını `tr.ts` / `i18n` anahtarlarına taşı. | Erişilebilirlik (WCAG 2.2 AA), tema uyumu ve Türkçe bütünlüğü sağlanır. |

### P1 — Mimari Konsolidasyon ve Yüzey Bütünlüğü (3–6 Hafta)

| Sorun | Hedef Dosya / Bileşen | Somut Tasarım / Kod Değişikliği | Beklenen Etki |
| :--- | :--- | :--- | :--- |
| **`design-tokens.json` 0 tüketici & `52px` vs `56px` drift** | `src/shared/design-tokens.json`, `scripts/`, `src/renderer/src/index.css`, `tailwind.config.js`, `src/renderer/src/utils/theme.ts` | Tek yönlü build/codegen scripti kur: JSON'dan CSS değişkenleri, Tailwind config ve `theme.ts` sabitleri otomatik üretilsin; eksik `tonal-*`, semantik durum renkleri, `shadow-*`, `dur-*`/`ease-*` katmanlarını JSON'a taşı. `verticalRailCollapsedWidth` tek değere (`52px` veya `56px`) indirilsin. | Token sapmaları ve elle çoğaltma riski biter. |
| **`chrome-*` / `tonal-*` çift sözlüğü & `textColor.accent` gölgelemesi** | `tailwind.config.js:19-44,56-63`, `src/renderer/src/components/VerticalTabBar.tsx:360` | `textColor.accent` gölgelemesini kaldır; 12 ölü TW `tonal-*` sınıfını ya gerçek kullanıma geçir ya temizle; `rounded-r-*` isim çakışmasını net bir token önekiyle (ör. `rounded-ae-*`) ayır; `VerticalTabBar.tsx`'i `tonal-*` dönemine taşı; 13 ölü `--bg-app` alias'ını ve yanıltıcı `.bg-accent-soft/40` adlarını temizle. | Ana kabuk ve iç sayfalar tek token dilinde konuşur; CSS borcu küçülür. |
| **8 popover genişliği, 3 ikon/toggle kalıbı & `VaultHeader:174-179` istisnası** | `src/renderer/src/components/popovers/*`, `src/renderer/src/components/pages/vault/VaultHeader.tsx:174-179` | 3 kademeli popover genişlik sözleşmesi (`sm: 320px`, `md: 356px`, `lg: 384px`), tek başlık ikonu (`w-7 h-7 rounded-r-md`) ve tek toggle dili (`<ToggleSwitch>`) tanımla; `VaultHeader` özel `z-40` menüsünü `AnchoredPopover`'a taşı; 13 ham `z-40` çakışmasını `z-popover`/`z-modal` tokenlarına çek. | Tüm popover'lar tek bir sistem ailesi gibi davranır. |
| **4 görsel dönem ve ortak `PageHeader` / `EmptyState` eksikliği** | `WorkCanvasPage.tsx`, `VaultHeader.tsx`, `GlanceOverlay.tsx`, `ProfilesPageView`, `BookmarksPage`, `HistoryPage`, `DownloadsPage`, `ExtensionsPage`, `SettingsPage` | Ortak `<PageHeader>` (`max-w`, `w-9 h-9`, `font-display 22px`) ve `<EmptyState>` (`w-11 h-11`) bileşenleri oluştur; `WorkCanvasPage` kenarlıklı SaaS kartlarını kenarlıksız tonal kademeye çek; `Downloads`/`History` filtre pill rengini standartlaştır; `SettingsPage` başına tutarlı sayfa `h1` ekle; `GlanceOverlay` border-dashed/radius sapmasını gider. | "Başka uygulamaya geçmişim" kırılma noktalarının tamamı kapanır. |
| **1.981 arbitrary `text-[Npx]` ve `.aether-btn-primary` (6 kullanım)** | `tailwind.config.js`, `VaultPasskeysTab`, `TunnelPopover`, `AiPhase4Card`, `VaultCardsTab`, `ModalShell` | 6–7 kademeli semantik tipografi ölçeği tanımla (`micro/11`, `caption/12`, `body/13`, `subtitle/15`, `title/20–22`, `display/28–34`) ve `11px` yoğunluğunu `12–13px` bandına nefes aldır; inline `indigo`/`danger` butonları `.aether-btn-primary` / `.aether-btn-danger` sınıflarına çek; 9 özel `fixed inset-0` overlay'i mümkün olduğunca `ModalShell`'e bağla. | Tipografik hiyerarşi güçlenir, buton/modal davranışları tekilleşir. |
| **`ACCENT_PRESETS` ve `nord` kontrast açıkları** | `src/renderer/src/utils/theme.ts`, `src/renderer/src/index.css` | 6 eksik preset'e (`amber`, `cyan`, `emerald`, `sky`, `rose`, `violet`) `lightHex` değeri ekle; koyu yüzeyde `indigo`/`violet` ve `nord` `accent/surface` baz değerlerini AA ≥4.5:1 eşiğine çek; `theme-rose-pine`, `theme-forest`, `private-mode.high-contrast` eksik tokenlarını tamamla. | Tüm temalarda ve renk seçici swatch'larında AA+ tutarlılık sağlanır. |

### P2 — Zanaatkârlık, Anti-Slop ve Kimlik Olgunlaştırması (6–10 Hafta)

| Sorun | Hedef Dosya / Bileşen | Somut Tasarım / Kod Değişikliği | Beklenen Etki |
| :--- | :--- | :--- | :--- |
| **`AiAssistantPanel` chip soup & mega-header** | `src/renderer/src/components/panels/AiAssistantPanel.tsx:760-866` | 5–6 satırlık başlığı 2 sakin satıra indir; 9–12 pill chip'i taşma menüsüne veya bağlamsal açılır sekmelere taşı; segmented kontrol radius'unu `QuickNotesPanel`/`ReadingListPanel` ile eşitle; aynı bileşendeki `<Sparkles>` + `<Brain>` + `<Bot>` üçlemesini tek sade ikona indirge. | AI paneli profesyonel, sakin ve odaklı bir çalışma aracına dönüşür. |
| **`VaultUnlockScreen` pricing-card klonu & D3 iç içe kartlar** | `VaultUnlockScreen.tsx`, `VaultEntryDetail.tsx`, `VaultCardsTab.tsx` | 3 sütunlu `ring-2` fiyat kartı klonunu sade liste/radio kurulum akışına çevir; iç içe kart derinliğini `<=1` seviyesinde tut; `VaultCardsTab` ham `white/15`/`rose-600` sınıflarını semantik tokenlara çek. | Kasa akışı şablon SaaS yerine güven veren native bir masaüstü aracı gibi hisseder. |
| **`NtpBentoGrid` ve `LiveMetricsSummary` dashboard yorgunluğu** | `NtpBentoGrid.tsx`, `ntpTypes.ts`, `LiveMetricsSummary.tsx` | Varsayılan yeni sekmeyi 2–3 odak modülüne sadeleştir (bento kartlarını isteğe bağlı kıl); `ntpTypes.ts` 3-radial mor-pembe/turuncu "Nebula Ağı" mesh'ini daha rafine düşük kromalı tonal bir arka planla değiştir; `LiveMetricsSummary`'de 7 stat kartını hiyerarşik tek satır özet + tablo görünümüne indir. | Yeni sekme ve performans sayfası özgün, sakin karakter kazanır. |
| **69 mekanik `uppercase tracking-wider` micro-header & hibrit isimlendirme** | `src/renderer/src/i18n/locales/tr.ts`, `en.ts`, `WorkCanvasPage.tsx`, `VaultEntryDetail.tsx` | Tekrarlanan `font-mono uppercase teal` eyebrow şablonunu çoğunlukla normal case `font-medium` bölüm başlıklarına dönüştür (mono yalnızca gerçek veri/hash/kısayol için kalsın); hibrit isimleri sadeleştir (`Dikey (Aura)` → `Dikey`, `Pilot (Ajansal Stüdyo)` → `Otomasyon`, `Glance Önizleme` → `Hızlı Önizleme`). | Aether'in kendi sessiz, jargondan arınmış ürün sesi ortaya çıkar. |
| **`HIZLI ERİŞİM` favicon dengesi & dark-on-dark WebView kenar çizgisi** | `VerticalQuickLinks`, `src/renderer/src/index.css`, `src/renderer/src/App.tsx` | `HIZLI ERİŞİM` kutularında `SiteFavicon` boyutunu büyüt ve `framed` rozet / dengeli arka ton ekle; `#111416` çerçeve ile `#0f0f0f` koyu web sayfaları arasına `1px` düşük opaklıklı nötr iç ayırıcı (`rgba(255,255,255,0.06)` / token) ekle. | Ekran görüntüsündeki iki küçük ama yüksek görünürlüklü estetik kusur tamamen kapanır. |
| **Hareket tokenı aktivasyonu & `<Bot>/<Wand2>/<Flame>` dengesi** | `src/renderer/src/index.css:144-148`, genel UI ikonları | `--aether-dur-*` / `--aether-ease-*` tokenlarını Tailwind'e ve bileşenlere bağla; `Flame` ikonunu yalnızca yıkıcı veri silme eylemine sakla (performanstan çıkar). | Hareket ve ikon semantiği tüm üründe deterministik hale gelir. |

---

## 9. Uygulama & Final Doğrulama Özeti

Bu bölüm, §8 yol haritasının uygulanması ve denetim sonrası cilalama turlarının ardından doğrulanan güncel durumu özetler.

### 9.1 P0–P2 Kapanış Durumu (`17/19` Tam · `2/19` Bilinçli Kısmi)

- **Tamamlanan P0 maddeleri (6/7 tam):**
  - **#1 (`--mod-radius`):** Varsayılan/placeholder anahtarı `--mod-radius-scale` olarak düzeltildi; `index.css` geriye uyumlu `--mod-radius` fallback alias desteği ekledi.
  - **#2 (`applyThemeToDocument`):** Çağrılar nesne parametresine (`ApplyThemeOptions`) çevrilerek `workspaceTintHex`, `isPrivateMode`, `micaBackdrop` ve `studioPalette` korunur hale getirildi.
  - **#3 (`'cobalt'` & dil ızgarası):** `ThemePresetsCard.tsx` özel renk sıfırlaması `'cobalt'` değerine, `ThemeAppearanceSection.tsx` 8 dil ızgarası `grid-cols-2 sm:grid-cols-4` düzenine alındı.
  - **#4 (`Ctrl+Shift+A` & `Ctrl+B`):** `VerticalNavButtons.tsx` filtre tooltip'i gerçek aksiyonla eşleştirildi; `ShellShortcutController.tsx` son kullanılan yan paneli (`lastSidebarPanelRef`) geri yüklüyor.
  - **#6 (Footer, aktif sekme & tekil sayfalar):** `VerticalRailFooter.tsx` `totalBlocked` + `shield.blockedShort` ve kısa `tabs.sleepShort` etiketine geçti; `TabItem.tsx` aktif sekme `w-[3px]` şeridi ve `--aether-tonal-surface-highest` yüzeyi aldı; `SINGLETON_INTERNAL_HOSTS` (9 dahili sayfa) mevcut sekmeye odaklanır.
  - **#7 (Fitts, `#dc2626` & İngilizce kaçakları):** `AuraCaptionBar.tsx` sağa yaslı (`pe-0`) `WindowControls` yüksek kontrastlı çizgiyle güncellendi; `VerticalQuickLinks` ve `VerticalTodayArchive` aksiyon hedefleri `24×24px` (`w-6 h-6`) oldu; `ShieldPopover.tsx` `#dc2626` yerine `.aether-btn-danger` / `--aether-danger-*` kullanır; `ExtensionsPage.tsx` ve `AiAssistantPanel.tsx` i18n anahtarlarına taşındı.
- **Tamamlanan P1 maddeleri (5/6 tam):**
  - **#8 (Token codegen):** `scripts/sync-design-tokens.mjs` + `src/shared/generatedTokens.ts` devreye alındı; `verticalRailCollapsedWidth` `56px` (`w-14`) olarak eşitlendi (`pnpm run tokens:check` çıkış `0`).
  - **#9 (Sözlük & radius birliği):** `tailwind.config.js` `textColor.accent` gölgelemesi düzeltildi; `rounded-r-*` çakışması `rounded-ae-*` önekine taşındı; `VerticalTabBar.tsx` tonal tokenlara geçti; ölü `--bg-app` / `--bg-chrome` / `--text-primary` / `--border-subtle` alias'ları temizlendi.
  - **#11 (`PageHeader` / `EmptyState` & 4 dönem):** `src/renderer/src/components/ui/PageHeader.tsx` ve `EmptyState.tsx` iç sayfalara yayıldı (`Bookmarks`, `Downloads`, `Extensions`, `History`, `Performance`, `Settings` `h1`, `WorkCanvas` kenarlıksız tonal kartlar, `Vault*`); `HistoryPage`/`DownloadsPage` filtre pill rengi ve `GlanceOverlay` radius/border dili eşitlendi.
  - **#12 (Tipografi, buton & modal):** `text-[Npx]` kullanımı `1.981` → **`9`** (8 dosyada bilinçli display/diyalog boyutları); `.aether-btn-primary` `6` → **`62`** kullanıma çıktı; kalan özel tam-ekran katmanlar (`CommandPalette`, `RegionCaptureOverlay`, `VisualTabSwitcher`) semantik `z-modal` kullanır.
  - **#13 (Tema & kontrast):** 9 `ACCENT_PRESETS` girdisinin tamamına `lightHex` eklendi; koyu yüzeyde tüm preset'ler ve `nord` `accent/surface` AA eşiğinin üzerine çıkarıldı; tema bloklarındaki eksik tonal tokenlar tamamlandı.
- **Tamamlanan P2 maddeleri (6/6 tam):**
  - **#14 (`AiAssistantPanel`):** 2 satırlık sakin başlık, `rounded-full` pill sayısı `12 → 0`, `<Sparkles>` ve `<Brain>` tamamen kaldırıldı (`0`).
  - **#15 (`VaultUnlockScreen` & `VaultCardsTab`):** `divide-y` kurulum listesine geçildi (`0 ring-2`, `0 grid-cols-3`); ham `white/`/`black/`/`rose-` sınıfları kaldırıldı.
  - **#16 (`NtpBentoGrid`, `ntpTypes` & `LiveMetricsSummary`):** Düşük kromalı tonal arka plan gradyanları ve `divide-x` telemetri şeridi uygulandı.
  - **#17 (`uppercase tracking-wider`):** Aynı satırda `uppercase + tracking-wider` sayısı **`69 → 0`**; kalan 9 `uppercase` eşleşmesi JS seçenekleri veya bilinçli küçük etiketlerdir.
  - **#18 (`Hızlı Erişim` & sahne çizgisi):** `VerticalQuickLinks` `SiteFavicon size="lg" framed` kullanır; `--aether-stage-ring` / `.aether-stage-frame` koyu sahne ayrımını sağlar.
  - **#19 (Hareket tokenları & `<Flame>`):** `duration-ae-*` / `ease-ae-*` / `--aether-dur-*` tokenları bağlandı; `<Flame>` performans sayfasından çıkarılarak yalnızca yıkıcı silme/kural eylemlerine bırakıldı.
- **Bilinçli kısmi maddeler (2/19):**
  - **#5 (`Sidebar.tsx` & `Omnibox.tsx`):** `AuraCaptionBar` üst segmented switch tek `LayoutGrid` düğmesine indi ve `Sidebar.tsx` `railPinned` varsayılanı `false` oldu (`aether.sidebarRailPinned` korunur); ancak sabitlenmiş web uygulaması açıkken (`enabledApps.length > 0`) sağ ray otomatik görünür ve `Omnibox` `captionInline` genişliği `720px` yerine dengeli `max-w-[560px]` olarak tutuldu.
  - **#10 (`ControlCenterPopover` & `EcoPopover`):** 16/16 popover `AnchoredPopover` 3 kademeli genişlik sözleşmesine (`sm`/`md`/`lg`), `w-7 h-7 rounded-ae-md` başlık ikonuna ve `VaultHeader` menü taşımasına geçti; `popovers/controlCenter/` modülleri `8` `aria-pressed` tile + `2` `<ToggleSwitch>` ve `EcoPopover` `3` `ToggleSwitch` + `2` `aria-pressed` ile karma hızlı-erişim desenini korur.

### 9.2 Denetim Sonrası Cilalama Turları & Hijyen

- **`AuraCaptionBar.tsx`:** `grid-cols-[minmax(max-content,1fr)_minmax(160px,560px)_minmax(max-content,1fr)]` duyarlı ızgarası, `TunnelStatusButton` ve `ControlCenterPill` için `xl` etiket kırılımları, sağ küme sırası (`LayoutGrid` → `DownloadsBadgeButton` → `FocusTimerPill` → `TunnelStatusButton` → `ControlCenterPill` → ayraç → `WindowControls`) ve eşit `gap-2` uygulama kontrol aralığı.
- **`Omnibox.tsx` & `OmniboxUrlDisplay.tsx`:** Bekleme modunda aktif kalkan sayacı varken `balanceRightShield` + `sm:ps-5` ile optik merkezleme (dar `<640px` pencerelerde genişlik kaybı olmadan).
- **`VerticalNowPlayingCard.tsx`:** Kardeş sol ray bileşenleriyle hizalı `px-2.5 py-1.5` dolgusu, koyu Mica ray üzerinde net ayrım için `bg-tonal-tile border border-chrome-strong` yüzeyi ve `www.` öneki temizlenmiş alan adı gösterimi.
- **`TabItem.tsx`:** Dikey aktif/sesli sekmelerde başlık sağ dolgusunun sıkılaştırılmasıyla (`pe-[50px]` / `pe-7`) okunabilir başlık alanı genişletildi.
- **İç sayfalar alan verimliliği:** `BookmarksPage` (`1320px`), `PerformancePage` (`1280px`), `ExtensionsPage` (`1180px`), `NewTabPage`/`DownloadsPage`/`HistoryPage` (`1160px`), `SettingsPage` (`920px` + `244px` sol ray).
- **Mica alfa katmanları (`src/renderer/src/index.css`):** Koyu/özel başlık `0.98`, koyu/özel kenar çubuğu/çubuklar `0.88`, açık başlık `0.78`, açık kenar çubuğu/çubuklar `0.80` (derlenmiş CSS çıktısında doğrulandı).
- **Korunan sınırlar:** `Sidebar.tsx` sağ ray açma/kapama mantığı (`aether.sidebarRailPinned`) korundu. `src/renderer/src/utils/downloadIcons.tsx` dosyası da `rounded-ae-xl` tokenına taşınmıştır.
- **Wave 1–2 v4.6.0 hijyen ve RTL kapanışı:** `surface-2` (`tailwind.config.js`) ve `surface2`/`accentSoft30` (`design-tokens.json`) temizlendi; `--aether-workspace-tint` ve `--aether-ambient` CSS'te bağlandı; `.bg-accent-soft/40|/50|/60` `color-mix` ile düzeltildi; ölü `.aether-ntp-glass-bg` / `.aether-ntp-surface` CSS sınıfları ve yetim `StudioLayoutButton.tsx` / `NtpQuickControls.tsx` dosyaları kaldırıldı; **107** kullanılmayan i18n anahtarı 8 dilin tamamından eşzamanlı temizlendi; `ToggleSwitch` RTL thumb transformları (`rtl:-translate-x-[16px]`/`[2px]`/`[20px]`), `AnchoredPopover` RTL hizalama aynalaması, `VisualTabSwitcher` RTL ok terslemesi ve `StudioPaletteCard` klavye erişilebilirliği eklendi; `boot.rs` ve `aether-shell-native` `palette.rs` yüksek kontrast (`high_contrast: true`) WCAG AAA uyumu doğrulandı; 3 yıkıcı aksiyona (`AiPhase4Card` RAG temizleme, `TabGroupContextMenu` grup kapatma + `aria-modal="true"`, `ModsManagerCard` mod silme) 2 adımlı satır içi onay eklendi; 8 büyük bileşen (`PasswordPopover`, `TunnelPopover`, `TranslatePopover`, `VisualTabSwitcher`, `AiAssistantPanel`, `VaultPasskeysTab`, `Sidebar`, `StartupUpdaterSection`) bölünerek **tüm yerel dışı renderer `.ts/.tsx` dosyaları `<= 892` satır** altına indirildi.
- **Repo hijyeni (`.gitignore`):** Yerel `aether-sync-data/` dizini (içindeki `server.secret` dahil) diskten silinmeden `.gitignore` içine eklendi ve `git check-ignore aether-sync-data/server.secret` ile doğrulandı.
- **LOC güvenliği ayrıştırması:** `src/renderer/src/store/providers/TabsProvider.tsx` içindeki saf yardımcılar (`executeSiteSecurityRefresh`, `SINGLETON_INTERNAL_HOSTS`, `getInternalPageHost`, `buildNormalizedTabUrlMap`, `pruneTranslateStates`, `applyTranslateStateUpdate`, `resolveActiveTabForWorkspace`) `src/renderer/src/store/providers/tabsProviderHelpers.ts` (**`146` satır**) modülüne taşındı; `TabsProvider.tsx` **`1.000 → 875` satıra** indi ve `executeSiteSecurityRefresh` re-export edilerek tüm dış importlar korundu.

### 9.3 Doğrulanmış Statik Hijyen & Test Metrikleri

| Kontrol | Kapsam | Sonuç |
| :--- | :--- | :---: |
| Legacy `rounded-(sm\|md\|lg\|xl\|2xl\|3xl)` / `rounded-[Npx]` / bare `rounded` | `src/renderer/src/**` (`downloadIcons.tsx` dahil) | **`0`** |
| Ölü `surface-2` token / Tailwind sınıfı | `tailwind.config.js`, `src/shared/`, `src/renderer/src/` | **`0`** |
| Progress bar `origin-left` + `rtl:origin-right` eşleşmesi | `src/renderer/src/` | **`12/12`** *(Wave 2'de `PilotRunTimeline.tsx:260` dahil kapatıldı)* |
| Yönlü ikon `rtl:rotate-180` kullanımı | `src/renderer/src/` | **`46` satır** *(Wave 1'de eksik `19/19` ikon tamamlandı)* |
| `ToggleSwitch` RTL thumb transformları | `ToggleSwitch.tsx` | **`sm` & `md` tam** (`rtl:-translate-x-[16px]`/`[2px]`/`[20px]`) |
| Native/Boot yüksek kontrast (`high_contrast: true`) | `boot.rs` & `aether-shell-native/src/theme/palette.rs` | **WCAG AAA PASS** |
| Ham / verbose `shadow-(sm\|md\|lg\|xl\|2xl)` / `shadow-[var(--aether-shadow-*)]` | `src/renderer/src/components/**` + `shell/**` | **`0`** |
| `uppercase` + `tracking-wider` (her iki sıra) | `src/renderer/src/components/**` + `shell/**` | **`0`** |
| `backdrop-blur` / `backdrop-filter: blur(` | `src/renderer/src/components/**` + `shell/**` | **`0`** |
| `motion-reduce:animate-none` eksik `animate-pulse` | `src/renderer/src/components/**` + `shell/**` | **`0`** |
| `<Sparkles>` / `<Brain>` | `src/renderer/src/components/**` + `shell/**` | **`0`** |
| Yerel dışı renderer dosya boyutu | `src/renderer/src/` (`locales/` hariç) | **maks. `802` satır** (`store/contexts.ts`; önceki tepe `892` / split öncesi `991`) |
| `text-micro` (`11px`) oranı | `src/renderer/src/` (`locales/` hariç) | **`423 / 1910` (`%22.15`, hedef `<30%`; başlangıç `%50.6`)** |
| `pnpm run tokens:check` | `layout/mod.rs` (`17/17`) + `theme/tokens.rs` | **exit `0`** |
| `pnpm run lint` (`scripts/lint-frontend.mjs`) | AST (`typescript` API, `435` dosya) + semantik token | **`0` ihlal, `BASELINE_CAPS` `0/0` (`border-[var(--aether-*)]`: `0`, `bg-[var(--aether-tonal-*)]`: `0`)** |
| `pnpm run typecheck` (4 tsconfig) | Web, Test, Node, `workers/sync-relay` | **exit `0`** |
| Vite üretim derlemesi (`pnpm run build`) | Renderer paketi (`manualChunks`: `react-vendor` + `icons-vendor` + `i18n-*`) | **`0` uyarı** (`index-CCgsD_Q5.js` `498.35 kB` / `141.43 kB` gzip, `icons-vendor-DDzDAjf1.js` `78.63 kB` / `14.95 kB` gzip, `react-vendor-Bi39gKLN.js` `223.62 kB` / `69.42 kB` gzip, `index-ClOB4VYn.css` `158.95 kB` / `24.39 kB` gzip) |
| Test paketi (`pnpm run test`) | Tüm Vitest dosyaları | **`72` dosya** (`580` geçti, `0` hata, `2` opt-in `test:build` skip, `0` `act(...)` uyarısı; `test:build`: `3/3`) |

### 9.4 Görsel Doğrulama ve Ortam Notları

- **Üst-orta turuncu şerit (`y=0..3px`):** Ekran görüntülerinde pencere üst kenarında görünen sıcak/turuncu çizgi kullanıcının sistemindeki başka bir uygulamaya aittir; Aether Browser ile ilgisizdir.
- **Dar pencere taşma düzeltmesi (`1225x835`):** Dar pencere genişliğinde üst çubuk çakışmasını gideren responsive ızgara düzeltmesi kullanıcı tarafından temiz olarak doğrulanmıştır.
- **Önceki Kapanış Durumu (v4.6.2 temeli):** Önceki raporda açık bırakılan `.bg-accent-soft/40|/50|/60` `color-mix` uyumu, ölü `--mod-chrome-density` / `--mod-accent-override` tanımları, `downloadIcons.tsx` token uyumu, `ToggleSwitch` CSS değişken önceliği, `:where(.btn-ghost):hover:where(:not(:disabled))` özgüllüğü, `FullscreenChromeOverlay` + `ShellOverlaysLayer` popover sabitleme, `VaultRecoveryKeyModal` onay kapısı, kalıcı `aria-live` toast bölgeleri, `CommandPalette` `Shift+Tab`, `AiMemoryDrawer` ve `VerticalFoldersSection` 2 adımlı silme onayları, gerçek `liveItems` sayacı, `SplitViewStage` `tabId` / `0..3` bölme indeksleri, `useVerticalTabResize` RTL terslemesi, `OnboardingModal` 0-adet hata / Retry akışı, `ClearDataModal` toast düzeltmesi ve 11 ek ölü i18n anahtarının 8 dilden temizlenmesi tamamlanmıştır. *(Bölüm 3 ve 8'deki ilk denetim bulguları tarihsel başlangıç anlık görüntüsüdür.)*

### 9.5 Wave 2–3 Tasarım Sistemi Kapanışı (`DES-01`–`DES-13`, v4.6.2)

- **Sıfır düşen Tailwind v3 `[var(--...)]/NN` sınıfı (`DES-01`):** Tüm 74 kullanım / 30 benzersiz `[var(--...)]/NN` sınıfı `color-mix(in_srgb,var(--token)_NN%,transparent)` karşılığına taşındı (`ScreenshotPopover.tsx` içindeki son `var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))` fallback'i dahil). `scripts/lint-frontend.mjs` (`0` ihlal / `435` dosya) ve `tests/wave3-build-and-css-audit.test.ts` artık `/\[var\(--[^)]+\)\]\/\d+/` desenini küresel olarak yasaklar.
- **Z-index katman sıralaması (`DES-02`):** `design-tokens.json` ve `tailwind.config.js` `zIndex.chromeOverlay: 35` (`--z-chrome-overlay`) basamağını tanımladı; `#aether-floating-layer` `ShellOverlaysLayer.tsx` içinde `FullscreenChromeOverlay`, `MouseGestureOverlay`, `StatusBarPill`, `InlineAutofillRegion` ve `SpaceRoutePromptRegion` sonrasında konumlandırılarak yalnızca `ToastContainer` üstte bırakıldı.
- **RTL sekme şeridi ve odak/erişilebilirlik (`DES-03`, `DES-08`, `UX-01`–`UX-04`):** `HorizontalTabStrip` ve `useHorizontalTabStrip` RTL'de `Math.abs(el.scrollLeft)` sınırlarını, ters wheel deltasını, aynalanmış kaydırma chevron'larını ve `ArrowLeft`/`ArrowRight` odak geçişini uygular. F11 tam ekranda `CheckpointModalRegion`, `PermissionPromptRegion` ve `ToastContainer` mounted kalır; `Alt+Shift+Arrow` yeniden sıralama ve `Delete` kapatma (sabit sekmeler hariç) desteklenir; `overflow-hidden` kapsayıcı düğmeleri `focus-visible:outline-offset-[-2px]` / `ring-inset` kullanır.
- **Kontrast, NTP scrim ve Mica (`DES-04`, `DES-05`, `DES-06`):** `paper.accentText` (`#1e40af`) ve `nord.accentText` (`#a9c7ff`) tüm yüzeylerde (ve `tonalSurfaceHighest` dahil `computeAccessibleAccentText` kontrolünde) WCAG AA ≥4.5:1 sağlar. `NewTabPage` özel duvar kâğıdı scrim opaklığı `0.88` (HC `0.90`) seviyesine yükseltildi ve metin/dock bloklarına opak `bg-tonal-surface-low` altlığı eklendi. Zero-blur Mica/glass yüzeyler koyu/özel temalarda ≥`0.88`, açık/paper temalarda ≥`0.86` alpha ile doğrudan `var(--aether-mica-top-bg)` / `var(--aether-glass-bg)` üzerinden sürülür; mica kapalıyken `.aether-mica-header` opak `var(--aether-bg)` olur.
- **RGB `<alpha-value>` tokenları, focus shadow, `--mod-radius` ve Rust parity (`DES-07`, `DES-09`, `DES-11`, `DES-12`):** `--aether-accent-text-rgb` ve `--aether-status-*-fg-rgb` üretildi (`text-accent` derlemesi `rgb(var(--aether-accent-text-rgb) / var(--tw-text-opacity, 1))`); `--aether-shadow-focus` / `shadow-ae-focus` eklendi; `:root` içine `--mod-radius` beyan edildi ve `[data-aether-mods]` kancaları tüm sekme/kart/popover yüzeylerine bağlandı; `pnpm run tokens:check` artık `crates/aether-shell-native/src/layout/mod.rs` içindeki **17/17** Rust yerleşim sabitini doğrular.

### 9.6 v4.6.2 10/10 Remediation Status

- **11/11 tema WCAG semantik rozet & favicon kontrast matrisi (`nord` dahil):** `tests/wcag-theme-accent-matrix.test.ts` yalnızca 99 accent×tema kombinasyonunu değil, `*-fg` on `*-bg@tonalSurfaceHighest`, `@tonalTile`, `@sidebarBg`, `switchTrackOff`, aktif sekme ayrımı ve `.aether-favicon-tone-0..6` monogram tonlarını da tüm 11 temada AA (`>= 4.5:1`) ve 3 High-Contrast temasında AAA (`>= 7.0:1`) olarak doğrular.
- **Rust `theme/tokens.rs` & `layout/mod.rs` paritesi:** `pnpm run tokens:check` (`scripts/sync-design-tokens.mjs`) artık hem `crates/aether-shell-native/src/layout/mod.rs` (`17/17` sabit) hem de `crates/aether-shell-native/src/theme/tokens.rs` renk/opaklık değerlerini doğrular (`0` sapma).
- **`useModalInert` 9/9 özel overlay kapsamı:** 9 özel overlay (`BookmarksBar`, `CommandPalette`, `LockedSpaceGate`, `ReaderOverlay`, `RegionCaptureOverlay`, `TabContextMenu`, `TabGroupContextMenu`, `VisualTabSwitcher`, `NtpCustomizer`) ref-sayımlı `data-aether-inert-depth` / `inert` bastırma kancasını kullanır (`ModalShell.tsx` ortak yardımcıyı yeniden kullanır).
- **Tipografi, sakin NTP, araç şeridi ve hedef boyutu:** `text-micro` (`11px`) yoğunluğu `965` (`%50.6`) → **`423 / 1910` (`%22.15`)** düzeyine indirildi (`<30%` hedefi). `NtpBentoGrid` sakin **3 kartlı varsayılan** (`focus`, `tasks`, `privacy`; `brief` ve `continue` isteğe bağlı) sunar; `NewTabPage` scrim opaklığı **`0.88`** (HC **`0.90`**). `AiPanelToolStrip` gizli yatay kaydırmayı kaldırıp 2 kompakt satırda tüm RAG/Skills/Memory araçlarını görünür kılar. `ControlCenter` (`popovers/controlCenter/`) **`8` `aria-pressed` tile + `2` `<ToggleSwitch>`** durumundadır ve `ControlCenterPill` WCAG 1.4.1 `sr-only` + dinamik `aria-label` etiketi sunar.
- **Otomatik AST lint & sıfır baseline sınırları:** Wave 3 `w3-lint-tokens-sweep` ile `scripts/lint-frontend.mjs` `no-raw-tonal-var-bg` / `no-raw-border-var` `BASELINE_CAPS` sınırlarını **`0/0`** düzeyine indirir (`border-[var(--aether-*)]`: `0`, `bg-[var(--aether-tonal-*)]`: `0`) ve `typescript` Compiler API tabanlı AST kontrollerini zorunlu kılar.
- **Bölgesel UX/i18n kapanışı:** 8 dilde **`2,213`** anahtar (%100 parite), `de.ts` içindeki 7 Almanca düzeltme, `StartupSection` yerelleştirilmiş yetenek rozetleri, `ShortcutsSection` `ModalShell` "Reset All" onayı + `shortcuts.webReservedHint`, `HistoryPage` tekil silmede Undo çubuğu ve `VaultHeader`/`NtpSearchBar` tam WAI-ARIA `role="menu"` klavye gezinimi `tests/v462-10of10-closure.test.tsx` ile doğrulanır. Backend/worker eşzamanlı durumu: `cargo test --workspace` **`1,163` passed / `0` failed / `3` ignored** (canlı WebView2 testleri), `workers/sync-relay` **`19/19` passed**.

### 9.7 v4.7 Full Audit Remediation Ledger (Visual Craft, Spatial UX, Frontend Arch & Native Windows)

> **Dürüstlük Notu:** v4.6.2 dönemindeki "10/10" öz-denetimi, statik token ve DOM kontrollerinin yeşil geçmesine karşın canlı ekran görüntüsünde (`2000×1074`, Warm Paper, Maximized Spatial Mode) CSS kaskad ezilmelerini, çalışma zamanı `opacity-65`/`/65` kontrast düşüşlerini, `İsl-*` ham kimlik sızıntısını ve sağ rayın gizlenmesiyle oluşan Spatial keşfedilebilirlik boşluğunu kaçırmıştı. v4.7 kapatma turu, bu 10 temel kusur sütununun tamamını kök nedeninden gidermiş ve statik kontrolleri davranışsal DOM + hesaplanmış WCAG matris + yeniden-render izolasyon testleriyle (`tests/v47-10of10-audit-remediation.test.tsx`) desteklemiştir.

| Sütun | Kapatılan Kök Kusurlar | Doğrulanan Dosyalar |
| :--- | :--- | :--- |
| **1. `isl-*` Kimlik Sızıntısı & Adacık Birliği** | `isl-*` yalnızca iç grup anahtarı olarak tutuldu; `deriveIslandDisplayLabel()` baskın alan adından/sekme başlığından okunabilir etiket üretir (`capitalize` kaldırıldı, `aria-label` insan-okunur). Auto Tab Island'lar manuel gruplarla aynı `.aether-group-card` anatomisine, `Ungroup` ikonuna ve sağ-tık `TabIslandContextMenu` + `TabGroupContextMenu` paritesine kavuştu. | `tabIslands.ts`, `VerticalTabGroupHeader.tsx`, `VerticalUnpinnedList.tsx`, `HorizontalTabGroupItems.tsx`, `TabIslandContextMenu.tsx`, `TabGroupContextMenu.tsx` |
| **2. Spatial Aura Üst Çubuk & Keşfedilebilirlik** | `AuraCaptionBar` tam pencere genişliğinde üst çubuğa taşındı (ölü `~500px` boşluk ve `VerticalNavButtons` ikilemi kaldırıldı); sol kümede gerçek `<NavigationCluster />`, sağ kümede `ToolbarExtensionStrip`, Sağ Kenar Çubuğu (`nav.toggleSidebar`), Tarayıcı Menüsü (`nav.openMenu`), eşit `h-7` yüksekliği, `1.75` `<ChromeIcon>` vuruş ağırlığı ve `font-sans` tünel hapı birleştirildi. Idle Spatial `Omnibox` 3-sütun optik merkezleme ve bekleme/hover'da Yer İmi Yıldızı + Sayfa Eylemleri sunar. | `App.tsx`, `AuraCaptionBar.tsx`, `Omnibox.tsx`, `ToolbarPrimitives.tsx`, `FullscreenChromeOverlay.tsx`, `UnifiedIslandBar.tsx` |
| **3. Yükselti Fiziği, `--aether-sidebar-bg` & Dikişler** | `.aether-tab-row-active` unlayered `--aether-tonal-surface-highest` ezmesi kaldırılarak tüm bağlamlarda `var(--aether-tonal-tile)` + `shadow-ae-rest` yükseltildi. `VerticalTabBar`'daki çakışan `bg-tonal-surface-low` kaldırıldı (`--aether-sidebar-bg` artık görünür). `BookmarksBar`/`SplitViewStage` çift 2px kenarlık tekilleştirildi; `framedCanvas` tam ekranda/büyütülmüş pencerede (`!windowState.isMaximized`) `VerticalTabBar`, `Sidebar` ve `GlassDrawer` köşelerini sıkıştırmaz; `StatusBarPill` `--aether-left-offset` değerine saygı duyar; `DEFAULT_SETTINGS.showBookmarksBar = false`, `micaBackdrop = true`. | `styles/sidebar-tabs.css`, `VerticalTabBar.tsx`, `Sidebar.tsx`, `GlassDrawer.tsx`, `BookmarksBar.tsx`, `SplitViewStage.tsx`, `ShellRegions.tsx`, `constants.ts` |
| **4. 11-Tema Hesaplanmış WCAG & Tema Bütünlüğü** | Tüm 11 temaya `--aether-text-hibernated` (`>= 4.6:1` AA / `>= 7.0:1` HC AAA), `--aether-text-protocol` (`>= 4.6:1` AA / `>= 7.0:1` HC AAA), `--aether-warning-dot` ve polarite-duyarlı 8 `--aether-group-*` rengi (`>= 3.0:1`) eklendi. `paper.elevated` (`#fdfaf3`) ve sıcak sepya gölgeler düzeltildi; `light` yüzey/metin kademeleri açıldı; `rose-pine` (`#c4a7e7`) ve `forest` (`#6ee7b7`) doğal vurgularına kavuştu; `computeStudioPaletteTokens` çoklu yüzey en kötü kontrastı hesaplar; Windows ClearType (`-webkit-font-smoothing: auto`) geri yüklendi. | `design-tokens.json`, `sync-design-tokens.mjs`, `styles/fonts.css`, `colorMath.ts`, `theme.ts`, `useThemeAppearanceController.ts`, `crates/aether-shell-native/src/theme/{palette,tokens,tests}.rs` |
| **5. Favicon, Hızlı Erişim & Omnibox Hijyeni** | `SiteFavicon` `url` + `title` ile `BookmarksBar`, `GlassDrawer`, `CommandPalette`, `TabSearchPopover`'da beslendi. `VerticalQuickLinks` `h-10 rounded-ae-lg`, çerçevesiz konsantrik ikonlar, mevcut açık sekmeye odaklanma (`Ctrl`/orta tık yeni sekme) ve satır içi düzenleme/sıralama kazandı. | `BookmarksBar.tsx`, `GlassDrawer.tsx`, `CommandPalette.tsx`, `TabSearchPopover.tsx`, `VerticalQuickLinks.tsx`, `SiteFavicon.tsx` |
| **6. Alt Bilgi, Boşta Uyutma & 8-Dil Sözlük** | Kalkan kapalıyken alt bilgi `"Kapalı"`/`"Off"` gösterir; `0` boşta sekmede 4 çağrı noktasının tamamı yeşil başarı yerine `'info'` (`tabs.noIdleTabsToSleep`) bildirimi verir. `tr.ts` ve tüm 8 dildeki ham enum/sözlük sızıntıları (`PausedForCheckpoint`, `imzaSayısı`, `Yükseltmeyi Sıfırla`, 4 farklı `assist` karşılığı, `48px`, `Alt çalışma alanı`, `Hızlı DPI`, `Kick`) temizlendi; 8 dilde 14 yeni anahtar %100 pariteyle eklendi. | `VerticalRailFooter.tsx`, `VisualTabSwitcher.tsx`, `buildActions.tsx`, `shortcutRunner.ts`, `i18n/locales/*.ts` |
| **7. Kısayollar, Ayarlar IA, Onboarding & Menüler** | `ShellShortcutController` kullanıcı yeniden atamalarını odaklanmış girdi alanlarında dinamik olarak tanır ve `VaultPage` `Ctrl+K` aramasına (`data-aether-scoped-search="true"`) yol verir. `SidebarAppsCard` Yapay Zekâ'dan Görünüm'e, Sekme Adacıkları & Fare Hareketleri Başlangıç'tan yeni Sekmeler ve Gezinme bölümüne taşındı. Onboarding Persona→Düzen isimlendirmesi hizalandı; `ControlCenterFooter` 4'lü hızlı sayfa çubuğu ve `TabContextMenu` kısayol ipuçları eklendi. | `ShellShortcutController.tsx`, `VaultPage.tsx`, `settingsCatalog.tsx`, `TabsNavigationSection.tsx`, `OnboardingSteps.tsx`, `BrowserMenuPopover.tsx`, `ControlCenterFooter.tsx`, `TabContextMenu.tsx` |
| **8. Ön Yüz Mimarisi & Performans** | `useSyncExternalStore` tabanlı `tabSelectorStore` kök `BrowserShell`, `Omnibox`, `Toolbar`, `UnifiedIslandBar`, `PrivateModeBadge`, `AuraCaptionBar`, `BookmarksBar` ve `ControlCenterPopover` bileşenlerini arka plan sekme güncellemelerinden izole eder; 12 gereksiz iç içe Context Provider konsolide edildi. Birincil kabuk bileşenleri eager paketlendi, `preloadHotMenus` kademeli idle kuyruğuna alındı, `index.html` iskeleti dikey düzene hizalandı, `useVerticalTabResize` 60fps CSS değişken sürüklemesine geçti, kanonik `<Button>`/`<Menu>`/`<ChromeIcon>` primitifleri oluşturuldu/uygulandı ve `LockedSpaceGate`/`NtpCustomizer` `ModalShell`'e taşındı. | `tabSelectorStore.ts`, `App.tsx`, `lazyComponents.ts`, `useShellEffects.ts`, `index.html`, `useVerticalTabResize.ts`, `components/ui/{Button,Menu,ChromeIcon}.tsx` |
| **9. Yerel Windows 11 & Rust Çekirdeği** | `lifecycle.rs`/`boot.rs`/`layout_chrome.rs` ilk pencere gösterimini `chrome:ready` (+150ms güvenlik zamanlayıcısı) sonrasına erteledi; `compositor.rs` Mica kapısını Win11 22H2 `22621` sürümüne sabitledi; `app.manifest` + `build.rs` `PerMonitorV2` ve Win10/11 `<supportedOS>` manifestini gömdü; `win_subclass.rs` `HTMAXBUTTON` `WM_NC*` alt-sınıflamasını ve `event:max-button-hover` senkronunu tamamladı; `cutouts/region.rs` büyütülmüş MPO hızlı yolunu korurken çerçeveli pencerede `CreateRoundRectRgn` kırpmasını etkinleştirdi; `session_lifecycle.rs` tekil sekme meta-verisi için `event:tab-patch` delta olayını yayınlar; `docs/ARCHITECTURE.md` 3-ortamlı (`chrome_env`/`direct_env`/`tunneled_env`) gerçek mimariyle hizalandı. | `crates/aether-app/{app.manifest,build.rs}`, `lifecycle.rs`, `boot.rs`, `layout_chrome.rs`, `compositor.rs`, `win_subclass.rs`, `cutouts/{region,win32}.rs`, `session_lifecycle.rs`, `WindowControls.tsx`, `docs/ARCHITECTURE.md` |

> **Kalan Platform Notu:** Tüm birim, davranışsal, WCAG kontrast, derleme, AST lint ve Rust workspace testleri otomasyonda %100 geçse de, son görsel doğrulama (Win11 22H2+ canlı Mica dokusu, ClearType alt-piksel keskinliği, Snap Layouts hover açılır penceresi ve yuvarlatılmış çerçeveli WebView2 köşe kırpması) yeniden derlenen `aether-browser.exe` masaüstü penceresinde canlı gözle onaylanmalıdır.
