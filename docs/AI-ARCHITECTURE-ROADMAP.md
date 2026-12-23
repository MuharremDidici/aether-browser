# Aether Browser — AI Mimarisi ve Uygulama Yol Haritası (Faz 1 → Faz 4)

Bu belge, Aether Browser'ın çift duruşlu (**Pure / Assist / Pilot**) yapay zekâ ve otonom tarayıcı ajanı mimarisini Faz 1'den Faz 4'e kadar tanımlar. Her faz; somut veri modellerini, IPC sözleşmelerini, crate sınırlarını, güvenlik güven sınırlarını, dosya sahiplik haritasını ve CI kabul kriterlerini içerir.

> [!IMPORTANT]
> Temel ilke **varsayılan olarak sıfır ayak izi (`Pure`)** ve **fail-closed güvenliktir**. `Pure` modda hiçbir AI iş parçacığı, MCP alt süreci, yerel IPC borusu, RAG indeksi, zamanlayıcı, mikrofon tutamacı veya bağlam menüsü AI komutu etkin değildir.

### Uygulama Durumu (Faz 1 → Faz 4 — Shipped)

| Faz | Durum | Çekirdek Modüller (`aether-pilot` / `aether-app`) | IPC / Olay Yüzeyi | UI Bileşenleri |
| :--- | :--- | :--- | :--- | :--- |
| **Faz 1** (Güvenlik, `@tab`, Bellek, `@ai`, Rewrite) | **Shipped** (`dec5442`, `6ce5f62`, `a6b89bd`) | `firewall.rs`, `memory.rs`, `ipc_media_ai/{ai_core,ai_workers,handlers_ai}.rs`, `ipc_tabs/handlers_context.rs`, `webview2_hooks/context_menu.rs`, `locale_strings.rs` | `ai:rewrite-selection`, `pilot:memory-*`, `event:ai-inline-action`, `aether:ai-submit-prompt` | `AiComposer.tsx`, `AiMemoryDrawer.tsx`, `AiRewriteBar.tsx`, Omnibox `@ai` / `/ai` |
| **Faz 2** (Native Tool-Calling ReAct Pilot, Live TOCTOU) | **Shipped** (`58dc651`, `eef9778`, `a5e6289`, `559979e`) | `agent_loop.rs`, `checkpoints.rs`, `perception.rs`, `browser/pilot_runner.rs`, `translator/`, `cdp/ax_tree.rs` | `pilot:run-{start,cancel,status}`, `pilot:checkpoint-{approve,reject}`, `event:pilot-step-updated`, `event:pilot-checkpoint` | `PilotRunTimeline.tsx`, `CheckpointModal.tsx`, `useAiControls.ts` |
| **Faz 3** (`Aether Work`, Skills, Multimodal Vision) | **Shipped** (`87d6c48`) | `expeditions.rs`, `skills.rs`, `browser/work_orchestrator.rs`, `cdp/capture.rs`, `translator/`, `ipc_media_ai/mod.rs` | `work:{expedition-start,expedition-cancel,canvas-get,canvas-export-md}`, `pilot:skills-{list,upsert,delete,run}`, `ai:capture-tab-screenshot`, `event:work-updated` | `WorkCanvasPage.tsx` (`aether://work`), `AiSkillsDrawer.tsx`, `AiVisionAttachments.tsx` |
| **Faz 4** (Yerel Hibrit RAG, Yerel Ses, Unified Policy, Bounded Scheduler) | **Shipped** (Wave-1 UI + Backend; Wave-2 IPC wiring) | `rag.rs`, `policy.rs`, `scheduler.rs`, `browser/rag_manager.rs`, `browser/task_scheduler.rs`, `voice_local.rs` | `rag:{search,reindex,clear}`, `voice:{start,stop,status,model-download}`, `pilot:tasks-{list,upsert,delete,pause}`, `event:voice-transcript`, `event:pilot-task-event` | `AiPhase4Card.tsx`, `AiRagCitationsDrawer.tsx`, `AiVoiceIndicator.tsx` |

---

## 1. Sistem Mimarisi

```mermaid
flowchart TD
    UI["Renderer UI (React / Vite)"]
    OMNI["Omnibox (@ai / /ai) ve AiAssistantPanel"]
    CTX["Native WebView2 Context Menu (context_menu.rs)"]
    IPC["Tauri / WebView2 IPC Katmani (ipc_media_ai, ipc_v4, ipc_tabs)"]
    CORE["BrowserEngine (crates/aether-app)"]
    PILOT["PilotSlot (crates/aether-pilot)"]
    FW["4-Katmanli PromptInjectionFirewall"]
    TAINT["Katman 3: TaintTracker (Cross-Origin)"]
    POLICY["Faz 4: UnifiedActionPolicy (policy.rs)"]
    AX["SanitizedAxTree ve build_verify_handle_script"]
    CP["CheckpointAuthority (HMAC-SHA256 + TOCTOU)"]
    MEM["MemoryStore (aether://pilot-memory)"]
    AGENT["Faz 2: ReAct agent_loop.rs / pilot_runner.rs"]
    EXP["Faz 3: ExpeditionManager, skills.rs ve WorkCanvas"]
    MCP["McpCommandRouter + mcp_bridge (Named Pipe / UDS)"]
    CLI["aether-cli / aether-mcp"]
    LLM["LLM Saglayicilar (Local Ollama / llama.cpp / BYOK)"]
    RAG["Faz 4: HybridRagIndex (rag.rs / rag_manager.rs)"]
    SCHED["Faz 4: BoundedScheduler (scheduler.rs / task_scheduler.rs)"]
    VOICE["Faz 4: Opt-in Local Whisper (voice_local.rs)"]

    UI --> OMNI
    OMNI --> IPC
    CTX --> CORE
    IPC --> CORE
    CORE --> PILOT
    PILOT --> FW
    FW --> TAINT
    PILOT --> POLICY
    POLICY --> AGENT
    POLICY --> EXP
    POLICY --> SCHED
    POLICY --> MCP
    PILOT --> AX
    PILOT --> CP
    PILOT --> MEM
    CLI --> MCP
    CORE --> LLM
    FW --> LLM
    EXP --> UI
    PILOT --> RAG
    CORE --> VOICE
```

---

## 2. Güvenlik Güven Sınırları

Aether'in tüm AI ve ajan özellikleri tek bir merkezi güven modeline bağlıdır. Güvenilmeyen web içeriği ile ayrıcalıklı tarayıcı kabuğu (privileged shell) kesin sınırlarla ayrılır.

### 2.1 `Pure` Modu: 0-Thread / 0-Pipe / Backend Kapısı

| Katman | `Pure` Mod Davranışı | Doğrulama Noktası |
| :--- | :--- | :--- |
| `PilotSlot` | `PilotSlot::Dormant` (0 heap tahsisi) | `crates/aether-pilot/src/lib.rs` |
| Worker Thread | `active_thread_count() == 0` | `PilotSlot::active_thread_count` |
| MCP Alt Süreçleri | `active_subprocess_count() == 0` | `PilotSlot::active_subprocess_count` |
| Yerel Köprü (`mcp_bridge`) | Dinleyici durdurulur, `mcp-bridge.json` silinir | `sync_mcp_bridge_for_posture` (`crates/aether-app`) |
| Native Context Menu | `AI_CONTEXT_MENU_ENABLED = false` (`AtomicBool`) | `crates/aether-app/src/webview2_hooks/context_menu.rs` |
| Inline AI Eylem Handler | `self.pilot.is_dormant()` ise fail-closed drop | `crates/aether-app/src/browser/ipc_tabs/handlers_context.rs` |
| UI Yetenek Kapısı | `capabilities.aiPosture === 'pure'` iken `@ai` gizli | `src/renderer/src/store/CapabilityGate.tsx` |
| Düşürme (`Pilot/Assist -> Pure`) | Tüm keşifler (`expeditions`) iptal, MCP token'ları `Zeroizing` ile sıfırlanır, bekleyen checkpoint'ler reddedilir | `PilotRuntime::shutdown`, `handle_pilot_set_posture` |

### 2.2 4-Katmanlı `PromptInjectionFirewall`

`crates/aether-pilot/src/firewall.rs` tüm sayfa bağlamı aktarımlarını 4 deterministik katmandan geçirir:

1. **Katman 1 — CSPRNG Nonce Spotlighting ve Etiket Kırılma Nötralizasyonu**:
   - Her istek için `OsRng` tabanlı 64-bit nonce (16 küçük hex karakter) üretilir.
   - Web içeriği `<untrusted_web_data nonce="...">...</untrusted_web_data nonce="...">` blokları içine alınır.
   - `untrusted_web_data`, `system`, `instruction`, `developer`, `assistant`, `tool_call` açılış/kapanış etiketleri `[neutralized-tag:<ad>]` biçiminde etkisizleştirilir.
2. **Katman 2 — Gizlilik Duruşu LLM Politikası (`enforce_llm_policy`)**:
   - `TabPrivacyContext { is_private, is_forgetful, strict_isolation }` alanlarından herhangi biri `true` ise yalnızca yerel uç noktalara izin verilir (`LlmEndpointKind::LocalOllama`, `LocalLlamaServer`, `LocalWebGpu`).
   - `CloudByok` ve `ManagedZdr` uç noktaları `FirewallViolation::PrivateTabRemoteLlmBlocked` hatasıyla engellenir.
   - `handlers_ai.rs` içinde `ai:chat`, `ai:chat-stream` ve `ai:summarize-tab` yolları hem preflight hem DOM çıkarımı sonrası bu kapıdan geçer.
3. **Katman 3 — `TaintTracker` (Cross-Origin Veri Sızdırma Koruması)**:
   - Okunan `http://` ve `https://` sayfalarının `canonical_origin` değeri (`scheme://host[:port]`) oturum taint kümesine (`tainted_origins`) işlenir.
   - Otonom navigasyon, POST veya araç çağrılarında `check_outbound_action(target_url)` çalışır; kaynak origin taint altındaysa, aynı origin veya kullanıcı onaylı `allowlisted_destinations` dışındaki hedefler `CrossOriginExfiltrationBlocked` ile durdurulur.
   - Duruş `Pure` moduna çekildiğinde `taint_tracker.reset()` çağrılır.
4. **Katman 4 — Gizli Unicode ve Beacon Temizliği (`sanitize_hidden_unicode_and_beacons`)**:
   - Unicode Tags (`U+E0000..=U+E0FFF`), zero-width/bidi kontrol karakterleri (`U+200B..=U+200F`, `U+202A..=U+202E`, `U+2060..=U+206F`, `U+FEFF`) ayıklanır.
   - Dış URL içeren Markdown (`![alt](https://...)`) ve HTML `<img src="//...">` izleme beacon'ları `[beacon-stripped]` veya `[image:alt]` ile değiştirilir.

Ek olarak **algılama katmanı** (`crates/aether-pilot/src/perception.rs`), `SanitizedAxTree::from_raw` ile `display_none`, `visibility_hidden`, `aria_hidden`, düşük opaklık (`opacity < 0.05`), sıfır/alt-piksel kutular (`min_dimension_px < 1.0`) ve düşük WCAG 2.1 kontrastlı (`contrast_ratio < 1.20`) gizli prompt tuzaklarını deterministik olarak eler ve yalnızca görünür/etkileşimli düğümlere geçici `e1`, `e2`, ... handle'ları atar.

### 2.3 Tek `CheckpointAuthority` ve TOCTOU `dom_node_hash`

`crates/aether-pilot/src/checkpoints.rs`, dahili Pilot döngüsü ve harici MCP istemcileri için **tek onay otoritesidir**:

- **Risk Sınıflaması (`classify_action`)**:
  - `Tier0ReadOnly`: `ReadDom`, `Scroll`
  - `Tier1LowRisk`: `NavigateSameOrigin`, `ClickSafe`
  - `Tier2MediumConfirm`: `NavigateCrossOrigin`, `FormInput`
  - `Tier3HardStop`: `FormSubmit`, `PaymentCheckout`, `LoginOAuth`, `DeleteResource`, `FileUpload`, `FileDownload`, `VaultAccess`, `ExternalNetworkPost`
- **Kriptografik Onay (`CheckpointGrant`)**:
  - Ayrıcalıklı kabukta tutulan `Zeroizing<[u8; 32]>` anahtarıyla `HMAC-SHA256` imzalanır.
  - Doğrulama `subtle::ConstantTimeEq` ile sabit zamanlı yapılır.
  - `consumed_grants` kümesi replay saldırılarını önler (tek kullanımlık).
  - `issued_at_unix` / `expires_at_unix` ile kısa TTL zorunludur.
  - `expected_dom_node_hash` (SHA-256) ile canlı hedef düğümün `dom_node_hash` değeri (`compute_dom_node_hash` + `build_verify_handle_script`) yürütme öncesinde tekrar karşılaştırılır; uyuşmazlıkta `CheckpointError::ToctouDomNodeChanged` döner.

### 2.4 `ExternalAgentPolicy` ve Yerel Köprü

`crates/aether-pilot/src/mcp.rs` ve `crates/aether-app/src/mcp_bridge.rs`:

- **Politika Düzeyleri**: `Blocked`, `ReadOnly`, `InteractiveWithCheckpoints`, `AutonomousLocalhost`.
- **Zorunlu Kilit**: `is_private == true` veya `strict_isolation == true` workspace'lerde `effective_policy()` her koşulda `ExternalAgentPolicy::Blocked` döner.
- **Loopback Sınırı**: `AutonomousLocalhost` yalnızca `is_loopback_http_url` (`localhost`, `127.0.0.1`, `::1`) hedeflerinde ve `Tier < Tier3HardStop` eylemlerinde doğrudan izin verir; tüm HTTPS siteleri ve tüm Tier-3 eylemleri checkpoint gerektirir.
- **Taşıma Güvenliği**: Windows Named Pipe / Unix domain socket; oturum başına 256-bit CSPRNG bearer token (`mcp-bridge.json`), `MAX_REQUEST_BYTES = 1 MiB`, `REQUEST_TIMEOUT = 75s`, `harden_sensitive_file` ve atomik yazma.

---

## 3. Faz Bazlı Mimari Tasarım

### Faz 1 — Güvenlik Sertleştirme, Bağlam Entegrasyonu, Bellek ve Doğrudan Giriş Noktaları *(Shipped)*

**Hedef**: Mevcut tek-sekme sohbet/özetleme altyapısını güvenli, çok-sekmeli, kullanıcı kontrollü bellekli ve tarayıcı içi giriş noktalarına (`@ai`, `/ai`, bağlam menüsü) sahip bir asistana dönüştürmek.

- **Kapsam**:
  1. **Güvenlik Sertleştirme**: `Pure` modda 0-thread/0-pipe/menü kapalı garantisi; `handlers_ai.rs` içinde `strict_isolation` ve `forgetful` denetiminin stream/sync/summarize yollarında tek biçimli uygulanması; oturum düzeyinde `SESSION_IPI_FIREWALL` taint paylaşımı.
  2. **Çoklu Sekme DOM ve `@tab` Referanslama**: Kullanıcının seçtiği sekmelerin (`tabIds`) DOM çıkarımının her kaynak sekme için ayrı `TabPrivacyContext` kontrolünden geçirilmesi (tek bir gizli/strict/forgetful sekme bile varsa bulut sağlayıcı engellenir) ve her sekme çıktısının ayrı nonce'lu `<untrusted_web_data>` bloğuyla spotlight edilmesi.
  3. **`MemoryStore` Enjeksiyonu ve CRUD**: `crates/aether-pilot/src/memory.rs` (`MemoryFact`, `MemoryStore`) üzerinden `aether://pilot-memory` arayüzü ve sohbet istemine seçici enjeksiyon (yalnızca `user_verified` veya eşleşen etiketli gerçekler, kaynak origin gösterimiyle).
  4. **Satır İçi Seçim Düzenleme (`ai:rewrite-selection`)**: Seçili metnin `SELECTION_MAX_CHARS = 5000` sınırıyla kırpılarak yeniden yazma/açıklama akışına gönderilmesi.
  5. **WebView2 Native Bağlam Menüsü AI Eylemleri**: `AI_CONTEXT_MENU_ENABLED` varsayılan `false`; etkin ve seçim mevcutken `"translate-selection"` altına `"ask-ai-selection"` ve `"rewrite-ai-selection"` eklenir (`LocaleStrings`: `ask_ai_selection`, `rewrite_ai_selection`, 8 dil: `en`, `tr`, `de`, `fr`, `es`, `ar`, `he`, `fa`). `handlers_context.rs` içinde `self.pilot.is_dormant()` ise fail-closed drop, aksi halde `event:ai-inline-action` olayı yayılır.
  6. **Omnibox `@ai` / `/ai` Doğrudan Mod**: `?` yalnızca zorunlu web araması için korunur. `capabilities.aiPosture !== 'pure'` iken `@ai ...` veya `/ai ...` girdisi `score: 1600` ile `type: 'ai'` önerisi üretir; gönderimde omnibox kapanır, AI kenar çubuğu (`setSidebarPanel('ai')`) açılır, gizli mod değilse `sessionStorage['aether.ai.pendingPrompt']` yedek olarak yazılır (gizli sekme/workspace'te `setPrivatePendingAiPrompt` kullanılır) ve `window` üzerinde `aether:ai-submit-prompt` CustomEvent'i tetiklenir.

- **Veri Modelleri**:
  - `MemoryFact { id, key, value, source_origin?, tags[], user_verified, created_at_unix, updated_at_unix }`
  - `AiInlineActionEvent { action: 'ask' | 'rewrite', text: string, tabId: string }`
  - `OmniboxSuggestion` (`type` birliğine Faz 1 Wave 2'de `'ai'` eklenir — `src/shared/types/settings.ts`)
  - `AiSubmitPromptDetail { prompt: string, includeContext: boolean }`

- **IPC Kanalları ve Olayları**:

| Tür | Kanal / Olay | Açıklama |
| :--- | :--- | :--- |
| Invoke (mevcut) | `ai:chat`, `ai:chat-stream`, `ai:summarize-tab`, `ai:list-models`, `ai:cancel` | Sohbet, akış, özetleme, model listesi, iptal |
| Invoke (Faz 1 yeni) | `ai:rewrite-selection` | Seçili metni verilen talimatla yeniden yaz / açıkla (Wave 2 bağlantısı) |
| Invoke (mevcut) | `pilot:memory-list`, `pilot:memory-upsert`, `pilot:memory-delete` | `MemoryStore` CRUD ve arama |
| Invoke (mevcut) | `pilot:set-posture`, `pilot:get-status` | Duruş geçişi ve `set_ai_context_menu_enabled` senkronu (Wave 2) |
| Event (Faz 1 yeni) | `event:ai-inline-action` | Native bağlam menüsünden `{ action, text, tabId }` gönderimi |
| DOM CustomEvent | `aether:ai-submit-prompt` | Omnibox `@ai` / `/ai` gönderim köprüsü |

- **Crate Sınırları**: `aether-pilot` (güvenlik/firewall/memory), `aether-app` (IPC, WebView2 bağlam menüsü, yerelleştirme, DOM çıkarım), `src/shared` (IPC/tip sözleşmeleri), `src/renderer` (Omnibox, `AiAssistantPanel`, `aether://pilot-memory`).

---

### Faz 2 — Yerel Araç Çağırma ve Sınırlı Tarayıcı İçi ReAct Pilot Döngüsü *(Shipped)*

**Hedef**: LLM'lerin yapılandırılmış araç çağırma protokolüyle (`tools` / `tool_calls` / `tool_use`) doğrudan tarayıcı içinde sınırlı adımlı ReAct döngüsü çalıştırmasını sağlamak.

- **Kapsam**:
  1. **Çok Sağlayıcılı Native Tool-Calling Adaptörü**:
     - OpenAI/Ollama uyumlu `tools` + `tool_calls` JSON şeması.
     - Anthropic Messages API `tools` + `tool_use` / `tool_result` eşlemesi.
     - Yapılandırılmış argüman doğrulaması (şema dışı alan/tip reddi).
  2. **Sınırlı ReAct Pilot Döngüsü (`PilotLoop`)**:
     - Mevcut `ax_tree`, `click`, `type`, `navigate`, `screenshot` yeteneklerini (`crates/aether-app/src/webview2_hooks/cdp/ax_tree.rs` ve `mcp_bridge`) yeniden kullanır.
     - Sert adım bütçesi (`max_steps`), toplam süre sınırı (deadline), eşzamanlı istek sınırı (`MAX_CONCURRENT_AI_REQUESTS = 3` ile uyumlu) ve iptal bayrağı (`AtomicBool`).
     - Her `navigate` / `click` / `type` öncesinde `TaintTracker::check_outbound_action` ve `McpCommandRouter::authorize` (birleşik politika) çalışır.
  3. **Canlı TOCTOU ve `CheckpointModal`**:
     - `Tier2` ve `Tier3` eylemlerinde döngü `PausedForCheckpoint` durumuna geçer.
     - `event:pilot-checkpoint` olayı `CheckpointModal`'ı ayrıcalıklı Chrome UI katmanında açar; kullanıcı `pilot:checkpoint-approve` / `pilot:checkpoint-reject` çağırır.
     - Onay sonrası eylem yürütülmeden hemen önce `build_verify_handle_script(backend_node_id, center_x, center_y)` çalıştırılır ve canlı `dom_node_hash` ile `CheckpointAuthority::verify_and_consume` doğrulanır.

- **Veri Modelleri**:
  - `PilotToolSpec { name, description, input_schema: Value, default_action_kind: ActionKind }`
  - `PilotToolCall { id, name, arguments: Value }`
  - `PilotToolResult { call_id, ok, output: Value, tainted_origin?: string, error?: string }`
  - `PilotRunState { run_id, tab_id, steps_used, max_steps, status: 'running' | 'paused-checkpoint' | 'completed' | 'budget-exhausted' | 'cancelled' }`
  - `CheckpointChallenge` (mevcut `src/shared/types/ai.ts`)

- **IPC Kanalları ve Olayları**:

| Tür | Kanal / Olay | Açıklama |
| :--- | :--- | :--- |
| Invoke (Faz 2 yeni) | `pilot:run-start`, `pilot:run-cancel`, `pilot:run-status` | Sınırlı ReAct döngüsü yaşam döngüsü |
| Invoke (mevcut) | `pilot:checkpoint-approve`, `pilot:checkpoint-reject` | HMAC imzalı onay / ret |
| Event (Faz 2 yeni) | `event:pilot-step-updated` | Adım günlüğü, araç adı, risk seviyesi ve bütçe sayacı |
| Event (mevcut) | `event:pilot-checkpoint`, `event:pilot-status-updated` | Canlı checkpoint modal ve durum senkronu |

- **Crate Sınırları**: `aether-pilot` (araç şeması, ReAct durum makinesi, bütçe, checkpoint/taint doğrulaması), `aether-app` (`translator` sağlayıcı adaptörleri, `ax_tree`/`build_verify_handle_script` çalıştırma, IPC), `src/renderer` (`CheckpointModal`, adım izleme paneli).

---

### Faz 3 — Gerçek `Aether Work`, Tekrar Kullanılabilir Yetenekler ve Multimodal Vision *(Shipped)*

**Hedef**: İzole arka plan araştırma görevlerini (`ExpeditionManager`), kaynak atıflı karşılaştırma tablolarını (`WorkCanvasBuilder` / `aether://work`), kullanıcı tarafından düzenlenebilir iş akışı yeteneklerini (Skills) ve ekran görüntüsü tabanlı Vision Q&A'yı devreye almak.

- **Kapsam**:
  1. **Gerçek `Aether Work` (`aether://work`)**:
     - `crates/aether-pilot/src/expeditions.rs` içindeki `ExpeditionManager` (`ws-pilot-<id>` izole konteynerleri, sert `max_steps`, `pause_for_checkpoint`, `resume`, `cancel_all`) canlı tarayıcı sekmelerine bağlanır.
     - `WorkCanvasBuilder` (`ComparisonRow`, `ComparisonCell`, `SourceCitation`) çok sekmeli araştırma sonuçlarını tıklanabilir kaynak çipleriyle `aether://work` sayfasına ve GFM Markdown dışa aktarımına (`to_markdown`) dönüştürür.
  2. **Tekrar Kullanılabilir Skills / Workflows**:
     - Bildirimsel (declarative) JSON/TOML tanımlı çok adımlı şablonlar (örn. "fiyat karşılaştır", "PR incele", "döküman özetle").
     - Her skill maksimum adım bütçesi, izinli araç alt kümesi ve zorunlu onay eşiği bildirir; hiçbir skill `Tier3HardStop` kontrolünü veya `TaintTracker`'ı atlayamaz.
  3. **Multimodal Vision (`image_url` / Base64 + CDP Ekran Görüntüsü Q&A)**:
     - `capture_fullpage_screenshot_raw_cdp` veya bölge yakalama (`screenshot:capture`) çıktısı kullanıcı onayıyla bellek içi PNG/WebP base64 verisine dönüştürülür.
     - Gizli/forgetful/strict sekmelerden alınan ekran görüntüleri **Katman 2** gereği yalnızca yerel vision modellerine (Ollama/llama.cpp) gönderilebilir.
     - Boyut ve piksel tavanı uygulanır; disk yazımı varsayılan olarak yapılmaz.

- **Veri Modelleri**:
  - `Expedition`, `ExpeditionStep`, `ExpeditionStatus` (mevcut `crates/aether-pilot/src/expeditions.rs`)
  - `WorkCanvas`, `ComparisonRow`, `ComparisonCell`, `SourceCitation` (mevcut `crates/aether-pilot/src/expeditions.rs`)
  - `PilotSkillManifest { id, name, description, version, max_steps, allowed_tools[], prompt_template, required_posture, min_tier_override? }`
  - `AiImageAttachment { mime_type: 'image/png' | 'image/jpeg' | 'image/webp', base64_data, source_tab_id?, width, height }`

- **IPC Kanalları ve Olayları**:

| Tür | Kanal / Olay | Açıklama |
| :--- | :--- | :--- |
| Invoke (Faz 3 yeni) | `work:expedition-start`, `work:expedition-cancel`, `work:canvas-get`, `work:canvas-export-md` | `Aether Work` orkestrasyonu ve dışa aktarım |
| Invoke (Faz 3 yeni) | `pilot:skills-list`, `pilot:skills-upsert`, `pilot:skills-delete`, `pilot:skills-run` | Yetenek kataloğu ve güvenli yürütme |
| Invoke (Faz 3 genişleme) | `ai:chat-stream` (`attachments?: AiImageAttachment[]`) | Multimodal Vision Q&A |
| Event (Faz 3 yeni) | `event:work-updated` | Keşif durumu ve `WorkCanvas` hücre güncellemeleri |

- **Crate Sınırları**: `aether-pilot` (Expedition/WorkCanvas/Skill manifest doğrulaması), `aether-app` (CDP screenshot, `ws-pilot-*` konteyner yaşam döngüsü, Vision payload dönüştürme), `src/renderer` (`aether://work`, Skill yöneticisi, görsel ekleme önizleme).

---

### Faz 4 — Yerel Hibrit RAG, Opt-in Yerel Ses, Birleşik Politika ve Zamanlanmış Görevler *(Shipped)*

**Hedef**: Tüm tarayıcı verisi üzerinde tamamen çevrimdışı çalışan hibrit arama/RAG, yerel sesli etkileşim, dahili+harici ajanlar için tek politika motoru ve bütçeli zamanlanmış görevler sunmak.

- **Kapsam (Uygulanan Modüller)**:
  1. **Yerel Hibrit RAG (`crates/aether-pilot/src/rag.rs`, `crates/aether-app/src/browser/rag_manager.rs`)**:
     - Saf Rust Okapi BM25 (`k1 = 1.5`, `b = 0.75`) + deterministik 64-boyutlu `i8` nicemlenmiş karakter-trigram / alt-kelime vektörleri (opsiyonel yerel Ollama embedding geçersiz kılma desteği) + RRF (`k = 60.0`) birleştirme ve 5.000 belge LRU sınırı.
     - Gizli (`is_private` / `ws-private`), forgetful ve `strict_isolation` workspace kayıtları indekse ve içe aktarıma **asla** alınmaz; `title` / `snippet` alanları `sanitize_hidden_unicode_and_beacons` ile temizlenir.
     - `Pure` modda bellek temizlenir (`rag.clear()`) ve `<data_dir>/pilot_rag_index.json` sertleştirilmiş atomik yazımla saklanır.
  2. **Opt-in Yerel Ses (`crates/aether-app/src/voice_local.rs`)**:
     - Varsayılan kapalı; izin verilen modeller (`ggml-{tiny,base,small}{.en,}.bin`) yalnızca açık kullanıcı isteğiyle sabitlenmiş HuggingFace `whisper.cpp` kaynağından (`512 MiB` sınır, atomik sertleştirilmiş yazım) indirilir.
     - Ham ses verisi **asla** buluta yüklenmez (`localOnly: true` değişmezi); yalnızca `10 MiB` sınırlı, düşüşte sıfırlanan bellek tamponlarında işlenir ve geçici WAV dosyası hata durumunda bile anında silinir. `Pure` moda geçişte `shutdown_voice_on_pure()` alt süreci sonlandırır ve tamponları temizler.
  3. **Birleşik Dahili + MCP Politika Motoru (`crates/aether-pilot/src/policy.rs`)**:
     - Dahili Pilot ReAct döngüsü, Skills, zamanlanmış görevler ve harici `aether-cli` / `aether-mcp` istemcilerinin tamamı tek bir `UnifiedActionPolicy` katmanından (`WorkspacePolicyContext` + `TaintTracker` + `CheckpointAuthority`) geçirilir.
  4. **Sınırlı Zamanlanmış Görevler (`crates/aether-pilot/src/scheduler.rs`, `crates/aether-app/src/browser/task_scheduler.rs`)**:
     - `every:Nm` / `every:Nh` / 5 alanlı cron görevleri yalnızca `Pilot` duruşunda ve `maxSteps` (`1..=12`), `maxDurationSecs` (`10..=300`), `allowedOrigins[]` sınırlarıyla çalışır.
     - Başsız (arka plan) koşuda herhangi bir `Tier2`/`Tier3` eylemi `PausedForCheckpoint` durumuna geçerek kullanıcı onayını bekler (`event:pilot-task-event`, sessiz otomatik onay yoktur).
     - `Pure` moda düşürme `scheduler.stop_all()` çağırır.

- **Veri Modelleri**:
  - `RagDocument { id, kind: 'history' | 'bookmark' | 'note', url, title, snippet, workspace_id, updated_at_unix }`
  - `RagQueryResult { doc_id, bm25_score, vector_score, rrf_score, citation: SourceCitation }`
  - `ScheduledPilotTask { id, name, skill_id, schedule_expr, workspace_id, max_steps, max_duration_secs, allowed_origins[], enabled, last_run_status }`
  - `VoiceSessionState { enabled, model_id, capturing, local_only: true }`

- **IPC Kanalları ve Olayları**:

| Tür | Kanal / Olay | Açıklama |
| :--- | :--- | :--- |
| Invoke (Faz 4 yeni) | `rag:search`, `rag:reindex`, `rag:clear` | Hibrit FTS + embedding arama ve indeks yönetimi |
| Invoke (Faz 4 yeni) | `voice:start`, `voice:stop`, `voice:status`, `voice:model-download` | Opt-in yerel Whisper kontrolü |
| Invoke (Faz 4 yeni) | `pilot:tasks-list`, `pilot:tasks-upsert`, `pilot:tasks-delete`, `pilot:tasks-pause` | Sınırlı zamanlanmış görevler |
| Event (Faz 4 yeni) | `event:voice-transcript`, `event:pilot-task-event` | Canlı dikte metni ve görev duraklama/bitiş bildirimleri |

- **Crate Sınırları**: Yeni opsiyonel özellik bayraklı modüller (`crates/aether-pilot` altında `rag.rs`, `scheduler.rs`, `policy.rs`; `crates/aether-app` altında yerel ses köprüsü ve zamanlayıcı sürücüsü), `crates/aether-core` (depolama ve gizlilik filtresi entegrasyonu), `src/renderer` (RAG kaynak çipleri, ses göstergesi, zamanlanmış görev ayarları).

---

## 4. Dosya Sahiplik Haritası

| Alan | Dosyalar / Dizinler | Sorumluluk |
| :--- | :--- | :--- |
| Çekirdek AI & Güvenlik | `crates/aether-pilot/src/{lib,firewall,checkpoints,perception,memory,agent_loop,skills,expeditions,rag,policy,scheduler,mcp,tidy_boost}.rs` | `PilotSlot`, 4-katmanlı IPI güvenlik duvarı, `CheckpointAuthority`, `SanitizedAxTree`, `MemoryStore`, ReAct `agent_loop`, bildirimsel `skills`, `ExpeditionManager` / `WorkCanvasBuilder`, `HybridRagIndex`, `UnifiedActionPolicy`, `BoundedScheduler`, `McpCommandRouter` |
| Tarayıcı AI IPC & Çalışma Zamanı | `crates/aether-app/src/browser/ipc_media_ai/{ai_core,ai_workers,handlers_ai,mod}.rs`, `crates/aether-app/src/browser/{pilot_runner,work_orchestrator,rag_manager,task_scheduler,ipc_v4}.rs`, `crates/aether-app/src/voice_local.rs` | `ai:*`, `work:*`, `rag:*`, `voice:*` ve `pilot:*` işleyicileri, concurrency limiti, `Pure` geçiş senkronu, yerel Whisper köprüsü |
| Native Bağlam Menüsü & Yerelleştirme | `crates/aether-app/src/webview2_hooks/context_menu.rs`, `crates/aether-app/src/locale_strings.rs`, `crates/aether-app/src/browser/ipc_tabs/handlers_context.rs` | `AI_CONTEXT_MENU_ENABLED` kapısı, 8 dilli etiketler, fail-closed `event:ai-inline-action` |
| DOM / CDP Algılama & Köprü | `crates/aether-app/src/webview2_hooks/cdp/ax_tree.rs`, `crates/aether-app/src/mcp_bridge.rs`, `crates/aether-cli/` | AX-tree çıkarımı, `build_verify_handle_script` canlı TOCTOU, authenticated Named Pipe / UDS |
| Paylaşılan Sözleşmeler | `src/shared/types/{ai,settings,tabs}.ts`, `src/shared/ipc/{channels,events,api,types}.ts` | TypeScript tipleri, `OmniboxSuggestion['type']`, `IPC_INVOKE`, `IPC_EVENTS` |
| Renderer Giriş ve Arayüz | `src/renderer/src/components/omnibox/{omniboxUtils,useOmniboxSuggestions,useOmniboxSubmit}.ts`, `src/renderer/src/components/panels/AiAssistantPanel.tsx`, `src/renderer/src/store/CapabilityGate.tsx` | Omnibox `@ai` / `/ai`, capability gate, AI paneli, `CheckpointModal`, `aether://work`, `aether://pilot-memory` |
| Testler | `tests/downloads-and-omnibox.test.ts`, `tests/ipc-rust-parity.test.ts`, `tests/v27-ai-streaming.test.tsx`, `crates/aether-pilot/src/lib.rs` (unit tests) | Regresyon, güvenlik duvarı, parity ve UI sözleşme testleri |

---

## 5. Faz Bazlı CI Kabul Kriterleri

Her faz birleştirilmeden önce aşağıdaki kapılardan geçmelidir:

### Ortak Zorunlu Kapılar (Tüm Fazlar)
- `cargo fmt --all -- --check` temiz.
- `cargo test -p aether-pilot` ve etkilenen `aether-app` birim testleri yeşil.
- `pnpm typecheck`, `pnpm test` ve `pnpm build` hatasız.
- `tests/ipc-rust-parity.test.ts` tüm yeni IPC kanalları ve olayları için %100 eşleşme doğrular.
- `Pure` mod regresyon testi: 0 thread, 0 alt süreç, `AI_CONTEXT_MENU_ENABLED == false`, `mcp-bridge.json` oluşturulmaz.

### Faz Özel Kriterleri
- **Faz 1**:
  - `? <sorgu>` zorunlu web araması olarak kalır (`tests/downloads-and-omnibox.test.ts`).
  - `@ai` / `/ai` yalnızca `aiPosture !== 'pure'` iken `score: 1600` ile `type: 'ai'` önerisi üretir; gizli sekmede `sessionStorage` yazılmaz.
  - `handlers_context.rs` testleri `Pure` fail-closed ve `SELECTION_MAX_CHARS` kırpma davranışını doğrular.
  - `locale_strings.rs` 8 dilin tamamında `ask_ai_selection` ve `rewrite_ai_selection` alanlarını boş olmayan değerlerle doğrular.
  - `MemoryStore` CRUD, `export_json` / `import_json` ve `user_verified` bayrağı test edilir.
- **Faz 2**:
  - OpenAI/Ollama ve Anthropic tool-call ayrıştırıcıları bozuk/bilinmeyen argümanları reddeder.
  - `CheckpointAuthority` testleri: geçersiz imza, süresi dolmuş onay, tekrar kullanım (replay) ve `ToctouDomNodeChanged` reddedilir.
  - ReAct döngüsü `max_steps` aşıldığında deterministik olarak `BudgetExhausted` ile durur; `TaintTracker` izin dışı cross-origin çıkışı engeller.
- **Faz 3**:
  - `ExpeditionManager` izolasyon konteyneri (`ws-pilot-*`) ve `cancel_all` (`Pure` geçişi) doğrulanır.
  - `WorkCanvas::to_markdown()` hizalama ve tıklanabilir `SourceCitation` çıktılarını korur.
  - Vision ekleri gizli/forgetful/strict sekmelerde bulut sağlayıcıya gönderilemez.
- **Faz 4**:
  - RAG indeksleme testleri gizli, forgetful ve strict workspace kayıtlarının sıfır sızıntıyla dışlandığını doğrular.
  - Yerel ses modülü `Pure` modda bellek/mikrofon bırakır; dış ağ çağrısı yapmaz.
  - Zamanlanmış görevler başsız `Tier2`/`Tier3` eyleminde otomatik onay vermeyip `PausedForCheckpoint` durumuna geçer.
