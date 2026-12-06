# リポジトリの地図（自動生成）

> `kit/repo-map.mjs`（Ksan1333/AgentRules）が作る。手で直さない。名前は行の頭の宣言を拾っただけなので、変える前に実物を読んで確かめる。
> 設計の意図・入口・触ってはいけない所は `ARCHITECTURE.md` に書く。

## .claude/skills/build-ui

- `SKILL.md`: 画面を作る・直す（Altair・Vega）

## (直下)

- `AGENTS.md`: Altair の決まり
- `ARCHITECTURE.md`: Altair の作り
- `CHANGELOG.md`: Changelog
- `CLAUDE.md`
- `README.md`: Altair
- `vite.config.ts`

## crates/altair-core/examples

- `agent_probe.rs`: Answer, main
- `dev_server.rs`: main, fill_sample, start_of_day_jst
- `edit_probe.rs`: main
- `relay_probe.rs`: main
- `voice_report.rs`: main

## crates/altair-core/src

- `acl.rs`: icacls, owner, seal_mirrors_root, deny, add_deny, seal_mirror, seal_worktree, reseal_worktrees, synchronize_denied, acl
- `apps.rs`: tool_specs, Resolution, resolve, tool_run, brief, refusal, match_apps, normalize, half_width, hiragana, acronym, looks_like_path, app, write_catalog, resolve_, catalog_
- `artifact.rs`: view_csp, Kind, as_str, parse, Block, Piece, split, find_open, push_text, clean_body, attr, title_of, marker, markers, store_reply, expand_for_model, apply_edits, Libs, uses_tailwind, libs_for, lib_tags, js_string, view_document, arts
- `chat.rs`: history_text, image_content, ChatLink, Event, reply, reply_with, reply_research, reply_full, add_reply, now_line, ToolCall, ToolCalls, push_line, is_empty, finish, delta_of, finish_of, is_reasoning, reasoning_of, refusal_text, Attached, with_files, title_of
- `clock.rs`: civil_from_days, days_from_civil, ymd, weekday_utc, minutes_of_day_utc, month_jst, month_range_jst, parse_month, jst
- `codemap.rs`: Lang, lang_of, max_indent, names, md_title, skipped, files_of, depth, repo_map, architecture, recent_commits, cut, context_text, today_line, sample, architecture_md_, git_
- `credential.rs`: decode_blob, read, write, delete, credential_
- `error.rs`: Error, Result
- `folder.rs`: Ctx, from_env, norm, inside, refuse_reason, is_key_file, Scan, large, scan, rel, Manifest, manifest, copy_tree, CopyInfo, source_changes, Record, safe, reflect, write_record, read_record, undo, init_copy, ctx, sample
- `git.rs`: GitError, GitResult, empty_hooks, command, run, run_wt, output, Wt, common_dir, same_path, worktree, mirror_origin, check_mirror_config, toplevel, default_branch, valid_branch, add_worktree, ensure_mirror, remove_worktree, Changed, parse_numstat, changed_files, bytecount_lines, safe_rel_path …ほか 7
- `github.rs`: GhRepo, valid_full_name, parse_list, GhFile, Compare, valid_sha, full_name_from_remote, compare_page, parse_compare, compare, clone_dest, gh, list, clone, origin
- `home.rs`: ksan_home, data_dir, work_root, common_rules
- `keys.rs`: KeySlot, slot, target, validate, KeyStore, read, write, delete, has, CredentialStore, MemoryStore, SharedKeys, default_store
- `ksanhub.rs`: RawApp, RawCatalog, CatalogApp, catalog_path, expand, LaunchTarget, launch_target, url_is_safe, env_vars, open_target, list, vars, cmd_
- `lib.rs`: now_ms, new_id
- `log.rs`: is_word_byte, is_uuid, is_git_sha, looks_secret, redact, RedactWriter, write, flush, Redacting, Writer, make_writer, prune, init
- `look.rs`: caption_colors, token
- `memory.rs`: is_secret, Command, command_of, guess_kind, tidy, fts_query, related, related_to_work, short_words, system_block, local_only, tool_spec, find, take, tool_run, remember_now, forget_now, parse_candidates, tick, extract
- `notify.rs`: Notice, new, urgent, link, once_ever, one_line, ToastHook, Watch, Notifier, hour_jst, day_start_jst, is_night, Fate, state, asks, choices_of, snooze_key, Answer, answer_effect, snoozed, decide, send, send_with_fate, deliver …ほか 9
- `pc_window.rs`: origin, owner_cookie_script, allowed_navigation, js_string
- `pctools.rs`: specs, confirm_summary, script_denied, clip, run_script, start_menu_dirs, collect_shortcuts, match_apps, folders, inside, github_slug, github, weather_days, weather_word, weather, Event, ics_time, add_hours, parse_ics, calendar, kurashi_input, kurashi_day, kurashi_weight, run …ほか 1
- `power.rs`: KeepAwake, start, set_busy, busy, set, idle_ms
- `pricing.rs`: Price, one, default_prices, claude, split_anthropic_usage, anthropic_usage_from_sse, free_by_rule, price_table, is_deepseek_peak, Usage, call_cost_usd, split_usage, hit_rate, flash, usage_
- `release.rs`: Bump, parse, next_version, unreleased, changelog_released, replace_json_version, replace_cargo_version, replace_spec_version, installer_name, bump_files, release_notes, current_version, Preview, preview, Status, busy, Runner, real_runner, Report, tail, start, failed, step, flow …ほか 5
- `repofs.rs`: is_secret, resolve, list_dir, read_text, find, walk, tree
- `search.rs`: Hit, Found, tool_spec, query_of, search, parse, tool_result, tool_result_numbered, sources_footer, sources_footer_with
- `selfupdate.rs`: Status, busy, clone_dir, is_altair_clone, refuse_reason, newest_installer, helper_script, tail, stash_command_line, stash_note, with_stash_note, stash_note_path, save_stash_note, load_stash_note, clear_stash_note, set, fail, run, head, start, flow, altair_, stash_
- `settings.rs`: HomeLook, AppIcon, Theme, Look, default, clamped, Budget, Fallback, FreeCloud, ClaudeWallet, WalletProposal, Notify, Snooze, Voice, Step, Steps, TempRepo, Tools, Settings, load, save
- `tailscale.rs`: cli, TsStatus, parse_status, ServeState, parse_serve, serve_command, run, status, serve_status, serve_on, refresh_login, watch_login
- `title.rs`: prompt_for, clean, auto, spawn
- `tools.rs`: ToolDef, catalog, ask_spec, parse_ask, ask, memory_add_spec, tasks_spec, spend_spec, apps_spec, app_open_spec, remind_spec, specs, run, confirm, confirm_summary, execute, env_vars
- `upload.rs`: Kind, sniff, pdf_text, clean_name, marker, parts, plain
- `wallet.rs`: month_key, next_month, months_from, ledger, pace, Status, start_of, status, mark_started, plan_gate, call_cap, call_gate, reason_text, Effect, rate_of, effects, propose, monthly, decide
- `work.rs`: EditRequest, Extra, WorkError, slug, short_id, external_provider, cut_text, worktree_of, git_dir_of, checked_source, source_repo, system_text, read_common_rules, start_edit, start_edit_with, paths_in, wrong_repo, vague_goal, plan_needed, needs_plan, launch, prepare_and_prompt, prepare_env, env_failed …ほか 15
- `workuser.rs`: valid_name, valid_root, new_password, q, script, run_elevated, Made, setup

## crates/altair-core/src/ai

- `capability.rs`: task_needs, Source, Confidence, confidence, Fact, default, unknown, known, over, aged, Location, DataPolicy, ModelCaps, trains_rule, new, overlay, provider_of, Needs, Cap, Reject, text, need_flag, need_len, judge …ほか 9
- `events.rs`: quiet_key, record, reason_text, text, fallback_body, app
- `mod.rs`: models, judge_in, local_for_task, route, quota_low, personal_chat, personal_text, trains, probe_cloud, openrouter_context, context_of, record, side_model, reasons, local
- `ollama.rs`: derived_name, valid_name, Ollama, local, at, get, post, tags, show, create_derived, probe_tools, read, probe_body, called_add, refresh, prepare, tick, fake_ollama, app, ollama
- `router.rs`: Kind, Health, World, Request, Candidate, Decision, needs_of, output_price, order, decide, transient, health_of, local, world, req

## crates/altair-core/src/db

`approvals.rs` `artifacts.rs` `conversations.rs` `devices.rs` `memories.rs` `mod.rs` `models.rs` `notices.rs` `repos.rs` `shots.rs` `subscriptions.rs` `tasks.rs` `tool_events.rs` `uploads.rs` `usage.rs` `wallet.rs`

## crates/altair-core/src/notify

- `ahead.rs`: CloneState, times, inspect, days_ago, release_notice, tidy_notice, open_todo, due_notices, Morning, line, speech, gather, tick, scan_clones, morning, speak_morning, git, repo, todo
- `push.rs`: b64, vapid, public_key, check_keys, payload, build, to_all

## crates/altair-core/src/opencode

- `check.rs`: CheckOutcome, strip_noise, decode_output, tail, sh_quote, script, run_check, run_as_user, run_local, utf8_
- `client.rs`: Event, session_id, ClientError, ClientResult, Client, fmt, new, base, call, health, create_session, prompt_async, reply_permission, reply_question, reject_question, abort, messages, stream_events, SseParser, feed, sse
- `config.rs`: Danger, pieces, glob, tool_globs, ask_rules, danger_of, ProviderLink, permission, plan_permission, tool_of, harmful_allow, rememberable, session_rules, opencode_config
- `env.rs`: EnvPlan, rust_vars, dropped, hooks_dir, fallback_user_env, child_env, prepend_path, owner_identity, git_bash_path, get
- `job.rs`: Job, kill_on_close, assign, drop
- `logon.rs`: wide, user_env, env_block, LogonChild, id, alive, exit_code, kill, drop, spawn_as, quote
- `mod.rs`: default_bin, LaunchPlan, opencode_root, bin_dir, worktrees, mirrors, rust, temp, remove_tree_best_effort, clean_old_temp, production, as_work_user, sync_bin, sync_owner_tools, Status, Reply, command_to_remember, ReplyError, Proc, alive, id, kill, Running, shutdown …ほか 23

## crates/altair-core/src/relay

- `mod.rs`: fatal_message, Route, default_routes, fallback_routes, KeySource, RelayConfig, production, Ctx, RunningRelay, port, token, base_url, chat_link, stop, start, token_guard, handle, chat, needs_of, Candidate, Fail, fail_response, retryable_status, is_local_model …ほか 23

## crates/altair-core/src/server

`api.rs` `approvals.rs` `artifacts.rs` `auth.rs` `chat.rs` `deneb.rs` `error.rs` `keys.rs` `ksanhub.rs` `live.rs` `memories.rs` `mod.rs` `models.rs` `notices.rs` `pairing.rs` `repos.rs` `spend.rs` `steps.rs` `tasks.rs` `tools.rs` `update.rs` `voice.rs` `web.rs` `window.rs`

## crates/altair-core/src/voice

`ask.rs` `audio.rs` `engines.rs` `flow.rs` `intent.rs` `mod.rs` `reading.rs` `report.rs` `split.rs` `wake.rs`

## crates/altair-core/src/work

`ahead.rs` `assist.rs` `batch.rs` `claude.rs` `deps.rs` `flow.rs` `folder.rs` `limits.rs` `merge.rs` `model.rs` `multi.rs` `question.rs` `sched.rs` `shots.rs` `steps.rs` `talk.rs`

## crates/deneb-core/src/agent

- `diff.rs`: Op, lines, ops, unified
- `mod.rs`: Approver, ask, FixedApprover, system_prompt, run, run_step, add_stats, prepare
- `path.rs`: Workspace, open, root, display, relative, resolve, outside, lexical_normalize, canonicalize_existing, strip_verbatim, temp_ws
- `tools.rs`: needs_approval, function, definitions, arg_str, arg_usize, truncate_middle, preview, edited, execute, list_dir, read_file, search, write_file, run_command, kill_tree, shell_command, decode_output, temp_ws, exec, crlf

## crates/deneb-core/src

- `autostart.rs`: AutostartResult, serve_host, ollama_candidates, find_ollama, start_ollama, stop_ollama, ensure_running, host_
- `bench.rs`: Question, Suite, BenchEvent, load_suites, normalize, auto_score, run, q
- `chat.rs`: SharedStore, uses_memory, lock, generation_params, preset_num_ctx, new_placeholder, ChatStart, prepare_send, prepare_send_with, prepare_regenerate, build_messages, build_messages_with, build_messages_full, format_file, compose_system, describe_attachments, explain_error, generate, strip_think, clean_title, fallback_title, auto_title, complete, parse_memory_lines …ほか 12
- `compare.rs`: RunMode, plan
- `error.rs`: Error, Result
- `export.rs`: to_markdown, step_status, to_json
- `hf.rs`: HfModel, HfFile, RawModel, RawEntry, valid_repo, parse_quant, is_quant_token, split_group, group_files, map_model, get_json, search, files, file, abliterated
- `kiln.rs`: KilnPrompt, send, json
- `lib.rs`: now_ms, new_id
- `lock.rs`: lock_enabled, lock_set, lock_verify, lock_clear
- `models_dir.rs`: hidden, powershell, ModelsDirStore, get, set, read_user_env, write_user_env, default_dir, home_dir, resolve, normalized, validate_destination, list_files, walk, total_size, is_blob, copy_models, remove_files, Probe, matches, write_probe, remove_probe, same_dir, models_dir_from_log …ほか 7
- `net.rs`: ensure_local, engine_client, hf_client
- `settings.rs`: EngineKind, Theme, Layout, AppIcon, Settings, default
- `vram.rs`: KvMeta, Fit, VramEstimate, kv_cache_bytes, required_bytes, judge, fit_message, estimate, kv, vram

## crates/deneb-core/src/db

`agentdb.rs` `attach.rs` `benchdb.rs` `comparedb.rs` `conv.rs` `memory.rs` `mod.rs` `preset.rs`

## crates/deneb-core/src/engine

`llamacpp.rs` `mod.rs` `ollama.rs` `stream.rs`

## crates/deneb-host/src

- `app.rs`: CmdResult, err, AppState, Approvals, ScreenApprover, ApprovalGuard, drop, ask, MovingGuard, settings, engine, keep_alive, spawn_serve, register, is_temp_conv, store_of_conv, store_of_message, sync_temp_preset, sync_temp_preset_of, stop_messages, vram_total, AfterReply, MemoryUpdated, spawn_generation …ほか 109
- `gpu.rs`: GpuInfo, nvml, read, disk_free, ram_free
- `lib.rs`
- `tauri.rs`: State, from_arc, arc, Target, deref, Emitted, Inner, AppHandle, PackageInfo, PathResolver, home_dir, data_dir, new, manage, try_state, state, emit, subscribe, path, package_info, exit, Manager, Emitter, Channel …ほか 2
- `tool_install.rs`: Asset, Progress, Latest, web_agent, work_dir, disk_error, fetch_release, pick_asset, download, verify, fetch_verified, extract_zip, run_hidden, find_in_path, ollama_exe, ollama_release, Busy, drop, claim, SetupStatus, ollama_setup_status, ollama_setup_latest, ollama_setup_install, ollama_setup_cancel …ほか 5

## crates/deneb-host/src/app

`dispatch.rs`

## docs

- `AI_ARCHITECTURE_PROPOSAL.md`: Altair AI アーキテクチャ提案
- `AI_SYSTEM.md`: Altair の AI の仕組み（モデル選び・評価・改善）
- `APP_SPECIFICATION.md`: Altair 仕様書
- `RELEASE_NOTES.md`: Altair 0.4.0
- `work-user.md`: 作業用ユーザーで OpenCode を動かす（M2-0）

## docs/design

- `README.md`: 画面の設計（docs/design）
- `avoid-list.md`: 避ける見た目（Altair・Vega）
- `design-system.md`: Altair・Vega のデザインの基準

## docs/design/prototype

- `README.md`: 触れる試作品（デザインの台の写し）
- `support.js`

## docs/m0

- `README.md`: M0（下調べ）の記録
- `opencode-web.md`: OpenCode の Web 画面で足りないもの（M0）
- `results.md`: M0（下調べ）の結果

## docs/m3

- `results.md`: M3-0：声の部品の準備と測った結果

## src-tauri

- `build.rs`: main

## src-tauri/src

- `caption.rs`: apply, set_caption_colors
- `lib.rs`: Ctx, run, start_core, open_main, show_main, window_action, build_tray, stop_server, fatal
- `main.rs`: main
- `other_audio.rs`: watch, own_pids, others_playing
- `voice.rs`: PcVoice, WakeItem, setup, register_hotkey, toggle, listen, start, Job, announce, run_turn, tray_tip, toggle_wake_from_tray, sync_wake, start_ear, wake_loop, answer_name, Hai, EarlySlot, wake_log, check_wake, MicState, MicHub, mic, MicGuard …ほか 23
- `webview_data.rs`: dir, create_main

## tools

- `analyze-usage.mjs`
- `artifact-libs.mjs`
- `make-icons.mjs`: svgFor, findEdge, withHeadlessEdge, render, icoBmp, ico
- `ui-shots.mjs`: screenOf, stopAndWait, findEdge

## tools/artifact-runtime

- `react.ts`: chartModule, showError, run

## tools/m0

- `bench.mjs`: keyFor, preflight, stopHelp, prepareRun, check, runOne, cmdRun, showBalances, showHitRates, cmdAll, cmdPrepare, cmdCheck, cmdTable, cmdVerify
- `check-bench.mjs`
- `check-relay.mjs`: runPrompt
- `measure.mjs`
- `probe-agent-rs.mjs`
- `probe-edit-rs.mjs`
- `probe-followup.mjs`: run
- `probe-local.mjs`
- `probe-m1.mjs`
- `probe-m2.mjs`
- `probe-opencode.mjs`: runScenario, withServer
- `probe-proxy.mjs`
- `probe-relay-rs.mjs`
- `probe-shell.mjs`: runScenario, withServer
- `probe-web.mjs`: scanAssets
- `report.mjs`
- `setup.mjs`: RG_VERSION
- `shot-web.mjs`

## tools/m0/lib

- `altair-config.mjs`: altairPermission, altairOpenCodeConfig
- `balance.mjs`: BALANCE_URL, balanceText, fetchBalance
- `bench.mjs`: MODELS, NOT_COUNTED, counted, stopReason, taskFiles, loadTask, makeSnapshot, applyHiddenTests, runCommands, buildPrompt, buildRetryPrompt, collectDiff, STOPPED, resultTable
- `credential.mjs`: decodeBlob, readCredential
- `fixture.mjs`: git, makeSampleRepo
- `mock-model.mjs`: estimateTokens, commonPrefixLength, readBody, sendJson, serializeRequest, systemText, deepseekUsage, startMockModel
- `opencode.mjs`: OPENCODE_VERSION, opencodeBin, OFFLINE_ENV, gitBashPath, noHooksGitEnv, prependPath, realRunEnv, childEnv, startOpenCode, EventHub, OpenCodeError, OpenCodeClient
- `paths.mjs`: ksanHome, m0DataDir, m0WorkDir, openCodeDataRoot, rgDir
- `pricing.mjs`: PRICES, DEFAULT_YEN_PER_USD, CN_HOLIDAYS, isDeepSeekPeak, callCostUsd, toYen, splitUsage, hitRate
- `report.mjs`: THRESHOLDS, MIN_CALLS, readJsonl, add, summarize, formatSummary
- `shots-temp.mjs`: tempBase, newTempDir, removeDirBestEffort
- `usage-relay.mjs`: readBody, lastUsageFromSse, OPENCODE_RETRY_PATTERNS, classifyUpstreamError, conversationKey, startUsageRelay

## tools/m3

- `probe-m3.mjs`: fakeUpstream, cer, speech, turn
- `probe-voice.mjs`: start, waitUp, synth, transcribe, cer
- `setup-voice.mjs`: sha256, fetchTo, extract

## web/deneb/shim

- `core.ts`: Channel, encode, fromBase64, invoke
- `dialog.ts`: OpenDialogOptions, SaveDialogOptions, ask, open, save
- `event.ts`: ensure, UnlistenFn, listen
- `webview.ts`: upload, getCurrentWebview
- `window.ts`: act, Window, getCurrentWindow

## web/deneb/src

- `App.tsx`: LockScreen, Shell, App
- `main.tsx`
- `vite-env.d.ts`

## web/deneb/src/components

`AgentSteps.tsx` `AppLogo.tsx` `Attachments.tsx` `Icon.tsx` `Markdown.tsx` `MarkdownView.tsx` `Menu.tsx` `MessageView.tsx` `Modal.tsx` `ModelSpec.tsx` `NavRail.tsx` `OllamaSetup.tsx` `Page.tsx` `SideNav.tsx` `Sidebar.tsx` `SidebarResizer.tsx` `StarMap.tsx` `StatusBar.tsx` `TitleBar.tsx`

## web/deneb/src/lib

`agent.ts` `api.ts` `attach.ts` `dateGroups.ts` `look.ts` `memory.ts` `modelSpec.ts` `pdf.ts` `starmap.ts` `text.ts`

## web/deneb/src/screens

`BenchScreen.tsx` `ChatScreen.tsx` `CompareScreen.tsx` `MemoryScreen.tsx` `ModelsScreen.tsx` `PresetsScreen.tsx` `SettingsScreen.tsx`

## web/public

- `sw.js`

## web/src

- `App.tsx`: App, Shell
- `main.tsx`
- `vite-env.d.ts`

## web/src/components

- `ApprovalCard.tsx`: ApprovalCard
- `ArtifactPanel.tsx`: ArtifactCard, ArtifactDraft, ArtifactPanel
- `BlackHole.tsx`: drawMini, BlackHole, VoidView, KeysSettings
- `Caption.tsx`: bubblesOf, Caption
- `Character.tsx`: useMouthImages, Character
- `ChatTasks.tsx`: ChatTasks, ChatTask
- `Cosmos.tsx`: Cosmos, useAmbience
- `FolderCard.tsx`: FolderCard
- `FolderPicker.tsx`: FolderChecked, FolderChoice, emptyFolder, folderReady, FolderPicker
- `GroupCard.tsx`: GroupCard
- `Icon.tsx`: IconName, Icon
- `Markdown.tsx`: Line, Markdown
- `Menu.tsx`: MenuItem, MenuState, useMenu, Menu
- `Modal.tsx`: Modal
- `ModelPicker.tsx`: ModelPicker
- `MultiRepoPicker.tsx`: strictest, MultiRepoPicker
- `Nav.tsx`: homeItem, useSideCollapsed, SideNav, BottomTabs
- `PlanCard.tsx`: message, PlanCard, StuckCard, MergeCard, QueuedCard, LimitCard, CheckStuckCard, StuckQuestion
- `QuestionCard.tsx`: QuestionCard
- `SideList.tsx`: CONVERSATIONS_CHANGED, conversationsChanged, mergeEntries, selectedOf, shortStatus, SideList
- `Stage.tsx`: Stage, StageNames
- `StatusBar.tsx`: StatusBar
- `TalkButton.tsx`: useVoiceStatus, TalkButton
- `TaskTalk.tsx`: sayHint, groupRows, ToolLine, Tools, Entry, TaskTalk
- `TitleBar.tsx`: windowAction, TitleBar
- `Toast.tsx`: useToast, ToastHost
- `WorkShots.tsx`: WorkShots

## web/src/lib

- `ambience.ts`: masterGain, DARK_SCALE, BELL_PARTIALS, CRYSTAL_SCALE, CRYSTAL_PARTIALS, impulse, lfo, Ambience
- `api.ts`: HomeLook, AppIcon, ThemeSetting, Look, Me, KsanHubApp, ApiError, api
- `artifact.ts`: ArtifactVersion, Artifact, ArtifactKind, kindOf, Segment, attr, pushText, splitMarks, findOpen, segments, lastMark, kindLabel, fileName, captionText, stripRuby
- `blackhole.ts`: LensMap, SHADOW_RATIO, lensMap, readVoid, makeSky, VoidHandle, swallowAt, SWALLOW_S, startVoid
- `chat.ts`: Conversation, ChatMessage, ChatEvent, parseSse, say, dayGroups, Attached, IMAGE_MAX, PDF_MAX, binaryKind, toBase64, imageParts, FILES_MAX, FILE_MAX, isTextFile, FilePart, fileParts, ExportMessage, toMarkdown, SearchResult, SOURCES_HEAD, splitSources
- `cosmos.ts`: Star, Floater, Needle, Streak, seeded, makeStars, makeFloaters, makeNeedles, makeStreaks, valueNoise, needleAngle, twinkle, sparkle, floaterAt, chartGeometry, moonGeometry, CRATERS, CHART_PERIOD_S, cloudDensity, SkyCenter, daySkyGeometry, dayChartGeometry, hexRgb, readColors …ほか 4
- `format.ts`: yen, percent, clock, ago, duration, greeting, jst, deepseekPeak, deepseekBand, whenLabel, statusLabel, stageOf, isWaiting, approvalQuestion, approvalDetail, tokens
- `live.tsx`: Live, useLive, LiveProvider, visibleApprovals, WAITING, waitingTasks, waitingCount, RUNNING, STOPPABLE, RESUMABLE_WHY
- `liveFrame.ts`: LiveFrame, parseLiveFrame
- `look.ts`: Surface, DEFAULT_LOOK, parseLook, resolveTheme, surfaceFromCookie, lookAttributes, systemDark, savedLook, applyLook, watchSystemTheme
- `markdown.ts`: Block, Inline, parseBlocks, parseInline, dedent
- `models.ts`: MODEL_SWITCHABLE, ModelChoice, localTaskChoices
- `mouth.ts`: Raster, MouthSpec, MouthFrame, MOUTHS, mouthLine, mouthFrame, mouthFrames, pickMouth
- `question.ts`: questionOptions, questionFromResult
- `route.ts`: Route, SettingsSection, NavKey, parseRoute, routeHash, navKey, go, useRoute
- `shots.ts`: ShotGroup, groupShots
- `siren.ts`: D_AEOLIAN, midiToHz, diatonicShift, Vowel, VOWELS, Phrase, PHRASES, SONG, BEAT_S, CANON_DELAY, songBeats, Voice, Siren
- `sky.ts`: hash01, orbitRadii, orbitPeriod, DoneTask, ConstellationStar, Constellation, constellations, DONE_DAYS
- `split.ts`: SplitPart, SplitSnapshot, SplitInput, set, subscribe, useSplit, splitSnapshot, SPLIT_MIN_CHARS, shouldSplit, TITLE_MAX_CHARS, titleFromGoal, runSplit, editParts, clearSplit
- `types.ts`: Task, TalkEntry, TaskEvent, ChangedFile, TaskShotInfo, TaskDetail, Fact, ModelInfo, Approval, AgentStatus, Spend, ClaudeWallet, ClaudeEffect, Device, TailscaleInfo, Repo
- `useData.ts`: Data, useData
- `voice.ts`: VoiceSettings, VoiceProposal, VoiceTiming, VoiceStatus, VoiceState, VoiceSnapshot, seconds, creditOf, set, subscribe, useVoice, voiceSnapshot, pcListen, focusConversation, stopSpeaking, warmVoice, saveVoiceSettings, previewVoice, playPreview, answerProposal, STATE_LABEL

## web/src/screens

- `Approvals.tsx`: WaitingTask, Approvals
- `Apps.tsx`: note, Apps
- `Chat.tsx`: localLabel, modelLabel, Chat, Thread, FoundImages, MessageBody, TextBody, MemoryLine, ProposalCard
- `Home.tsx`: summary, Home, Approvals, HeadActions, SimpleHome, VoiceLine, hourOf, polar, arc, bgStars, cut, labelBox, fits, findSpot, placeOthers, dialSize, useWindowSize, SkyDial, Sun, useSkyCenter, WakeRipple, SkyHome
- `Memory.tsx`: MemoryKind, Memory, KIND_LABEL, memoryNote, MemoryScreen
- `More.tsx`: More
- `Notices.tsx`: NoticeItem, NotifySettings, message, RecentNotices, useMuteKind, useAnswerNotice, NoticeRows, keyBytes, PushSetting, NoticesScreen, NoticeSettings
- `Pair.tsx`: Pair
- `ReleaseSettings.tsx`: RELEASE_STEPS, ReleaseSettings
- `Settings.tsx`: Settings, LookSettings, DeviceSettings, PairingCode, TailscaleBox, RepoManager, EditRepo, AddRepo, AgentSettings, toolText, ModelSettings, ToolsSettings, ToolConfigForm
- `Spend.tsx`: todayKey, SpendSummary, Spend, AddSubscription, WalletSection
- `StepsSettings.tsx`: Step, Steps, AskFirstSetting, STAGES, moveStep, toggleRepoOff, StepsSettings
- `Tech.tsx`: Arch, TechScreen
- `UpdateSettings.tsx`: UpdateSettings
- `VoiceSettings.tsx`: VoiceSettingsView
- `Work.tsx`: requestNewWork, MODELS, CLAUDE_OK, AGY_OK, taskMenu, WorkRows, LinesCell, scaleText, MergeAll, useWideSplit, Work, NewWork
- `WorkDetail.tsx`: WorkDetail, stageTimes, Request, Meter, Files, FileRow, parseDiff, Diff

テストのファイル 48 個は省いた。
大きさの上限（24000 バイト）のため、115 ファイルは名前を省いた。
