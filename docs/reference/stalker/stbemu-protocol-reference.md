# StbEmu — anonymized Stalker protocol reference

## 1. Scope and capture evidence

- Source: `stbemu_baseline.pcap`. Raw PCAPs remain private and untracked.
- Capture context and client metadata: STBEmu Free (`com.mvas.stb.emu.free`) captured on Chromecast with Google TV (Android 14, `armeabi-v7a`) via PCAPdroid local VPN without TLS decryption. On the wire, the client advertises emulated STB strings: `User-Agent` `MAG200 stbapp ver: 2 rev: 250`, `X-User-Agent: Model: MAG520; Link: WiFi`, `ver` (`ImageDescription: 2.20.02-pub-520; ImageDate: Thu Apr 29 15:17:55 EEST 2021; PORTAL version: 5.6.10; API Version: JS API version: 343; STB API version: 146; Player Engine version: 0x588`), `image_version=220`, `hw_version=1.7-BD-00`, `client_type=STB`, and `api_signature=262`. These are client-supplied emulation strings, not proof of portal software versions.
- Capture scenario: portal root discovery (`302` -> `/stalker_portal/c/index.html`) and JS/UI asset bootstrap, startup authentication and module/favourites initialization, live TV playback and channel switching (HLS HTTP/HTTPS), VOD/series browsing and episode MP4 playback (`200` + `206` range seeks), and playback teardown (`vod/del_link`, `vod/set_not_ended`, `stb/log`).
- Baseline duration: approximately 120 seconds (`120.530 s`); 193 reconstructed HTTP requests and responses each, including 87 paired portal GET requests.
- Method: raw-IP PCAP parsing, TCP sequence reassembly with retransmission overlap removal, HTTP/1.x framing, chunked decoding and JSON parsing. Requests paired with responses in stream order. Timing uses first observed request/response header bytes, not complete body transfer.
- Privacy: hosts, addresses, cookies, MACs, credentials, tokens, signatures, actual IDs, account values, media titles, descriptions, exact timestamps and stream URLs are omitted or replaced with consistent synthetic placeholders. Aggregate sizes/counts and protocol constants are retained. The examples are not replayable credentials.
- Scope is observational, not an official specification: unobserved actions, requirements, signature computation, caching persistence and client internals cannot be established. No external sources used. Inferred Media Hub strategies are isolated in §7 (and explicitly labeled wherever mentioned earlier).

## 2. Transport and session

All observed portal API calls use HTTP/1.1 GET to `/stalker_portal/server/load.php`. Query parameters below are URL-decoded for readability; encode each value when sending. `JsHttpRequest=1-xml` occurs on every observed portal request. The actual portal origin is replaced by `http://portal.example.invalid`.

```http
GET /stalker_portal/server/load.php?type=itv&action=get_all_channels&force_ch_link_check=&JsHttpRequest=1-xml HTTP/1.1
Cookie: mac=<MAC_ENCODED>; stb_lang=<LANG>; timezone=<TIMEZONE_ENCODED>; adid=<AD_ID>
User-Agent: Mozilla/5.0 (QtEmbedded; U; Linux; C) AppleWebKit/533.3 (KHTML, like Gecko) MAG200 stbapp ver: 2 rev: 250 Safari/533.3
Referrer: http://portal.example.invalid/stalker_portal/c/index.html
X-User-Agent: Model: MAG520; Link: WiFi
Authorization: Bearer <TOKEN_1>
Referer: http://portal.example.invalid/stalker_portal/c/index.html
Accept: */*
Cache-Control: no-cache
Host: portal.example.invalid
Connection: Keep-Alive
Accept-Encoding: gzip
```

Headers above are shown in their observed wire order (`Cookie` sends percent-encoded `<MAC_ENCODED>` and `<TIMEZONE_ENCODED>`, `stb_lang=en`, and `adid=<AD_ID>`). StbEmu sends both `Referrer` and `Referer` pointing to `/stalker_portal/c/index.html`, plus `Cache-Control: no-cache`. The initial `stb/get_types_list` (which also omits `X-User-Agent`) and `stb/handshake` omit the `Authorization` header; all 85 subsequent portal requests carry `Authorization: Bearer <TOKEN_1>`.

All 87 paired portal API responses were HTTP 200, `application/json`, and contained the envelope `{"js": ..., "text": ...}`. Content-Length (77 responses) and chunked transfer framing (10 responses) both occur. HTTP success does not establish action success: `js` may be `false`, `true`, empty (`[]`, `""`), scalar (`int`, `string`), array, or object. Non-portal HTTP responses in the baseline included `302` (`GET /` -> `/stalker_portal/c/index.html`), `304` (artwork revalidation), `404` (`/dial/ecp_SCPD.xml`, `/dial/dial_SCPD.xml`, `/favicon.ico`), and `200`/`206` (clear media fetches).

### Authentication sequence (observed)

1. `stb/get_types_list` (`~7.13 s`, unauthenticated) and `stb/handshake` (`~7.21 s`, unauthenticated, `token=` empty, nonempty `<PREHASH>`) overlap near startup. Handshake returns `token: "<TOKEN_1>"`, `random: "<RANDOM_1>"`, and `not_valid: 0`.
2. `stb/get_profile` (`~7.48 s`) sends `Authorization: Bearer <TOKEN_1>`, `prehash=<PREHASH>`, and `metrics` where `uid` equals `<DEVICE_ID>` and `random` equals `<RANDOM_1>`.
3. All 84 subsequent portal requests carry `Authorization: Bearer <TOKEN_1>`; no additional handshake is observed in the 120.530 s window.

The profile query includes `metrics` (JSON object with keys `mac`, `sn`, `model`, `type`, `uid`, `random`), model/firmware and device identification fields. See complete query variants in §5. Values and derivation of identity/signature material are deliberately not supplied. Profile data can contain passwords and account information: never log raw responses.

## 3. Observed workflows

### Startup and portal UI
- ~7.1–8.4 s: type check, handshake, profile, localization, preload images, modules, bulk EPG, all channels, favourites, watchdog and recording metadata. The capture also includes portal JavaScript/static UI assets.
- `itv/get_all_channels` returns 1,998 rows despite advertising 2,026 total items and `max_page_items=14`; `get_all_fav_channels` returns all 54 favourites despite the same page size. Do not treat bulk actions as paged list actions.
- `itv/get_epg_info&period=5` returns a map of 2,045 channel keys, ~3.54 MB decoded body.
- Favourites, radio, downloads, weather and account actions are observed later in startup/UI exploration. Watchdog calls occur roughly 59 s apart.

### Live TV and VOD
- Five live `itv/create_link` calls, each accompanied near the same time by `itv/set_last_id`; `stb/log` play/stop writes and `itv/set_fav_status` writes are also observed. Two `itv/get_short_epg` requests with `size=10` returned empty arrays.
- At ~63 s the VOD UI requests a category-independent list (`category=*`, `sortby=added`, `p=1`), alphabet, genres and years. The list advertised 42,909 items but returned 14 per request.
- Series traversal uses the same VOD endpoint with movie, season and episode IDs. Two selected series had 161 and 17 episodes respectively, but only first-page episode requests (`p=1`) are observed. There are no `p>1` VOD requests in this capture. On 9 of the 13 VOD calls, `row={0, 5}` appears after `JsHttpRequest=1-xml`; it is not a page number.
- Each episode file lookup is followed by `vod/create_link`; on stop, `vod/del_link`, `vod/set_not_ended`, and `stb/log` (`real_action=stop`) are seen. **Observation vs inference:** co-occurrence of these cleanup/logging calls with playback stop is observed; whether the portal requires them or rejects subsequent playback without them is not established.

### Playback transport
- Live `itv/create_link` sends a catalog command shaped `ffrt http:///ch/<CHANNEL_CMD_ID>`; response `js.cmd` is a bare playback URL (`4` HTTPS, `1` HTTP). VOD `vod/create_link` sends `/media/file_<FILE_ID>.mpg` and returns `js.cmd` shaped `ffmpeg <PLAYBACK_URL>` (`2` HTTP). Treat the returned link as opaque; do not reconstruct it from IDs.
- Baseline includes clear HLS master/media playlists (port 6061 HTTP) and MP4 `200` initial GETs followed by `206` ranged seeks carrying `If-Range` with Lavf UA (`Accept-Encoding: identity`, `Icy-MetaData: 1`); portal static assets and artwork (`200`/`304`) are also present. Sampled clear media GETs omit portal `Cookie` and `Authorization` headers. Some media bodies are incomplete at capture boundaries. No claim is made that all playback is HLS, that every generated link was consumed, or that any specific catch-up URL grammar was established.

## 4. Response contracts

### Sanitized lifecycle message fixtures (illustrative sequences)

The sanitized HTTP messages below are illustrative structures preserving observed sequence, parameter order, status codes, and response shapes using consistent synthetic identifiers (`<TOKEN_1>`, `<RANDOM_1>`, `<PREHASH>`, `<DEVICE_ID>`, `<CHANNEL_ID>`, `<CHANNEL_CMD_ID>`, `<MOVIE_ID>`, `<SEASON_ID>`, `<EPISODE_ID>`, `<FILE_ID>`, `<ITEM>`, `<OPAQUE_E>`). Fields shown as `"<...>"` in numeric or boolean positions represent JSON numbers (`<INT>`, `<NUMBER>`) or booleans (`<BOOL>`) per the schemas below.

**1. Portal discovery and session initialization (`GET /` -> `stb/get_types_list` + `stb/handshake` -> `stb/get_profile`)**

```http
GET / HTTP/1.1
Host: portal.example.invalid
```

```http
HTTP/1.1 302 Found
Location: http://portal.example.invalid/stalker_portal/c/index.html
```

```http
GET /stalker_portal/server/load.php?type=stb&action=get_types_list&JsHttpRequest=1-xml HTTP/1.1
GET /stalker_portal/server/load.php?type=stb&action=handshake&token=&prehash=<PREHASH>&JsHttpRequest=1-xml HTTP/1.1
```

```json
{"js":{"token":"<TOKEN_1>","random":"<RANDOM_1>","not_valid":0},"text":"<OMITTED>"}
```

```http
GET /stalker_portal/server/load.php?type=stb&action=get_profile&hd=1&ver=<VERSION_STRING>&num_banks=2&sn=<SERIAL>&stb_type=MAG520&client_type=STB&image_version=220&video_out=hdmi&device_id=<DEVICE_ID>&device_id2=<DEVICE_ID2>&signature=<SIGNATURE>&auth_second_step=1&hw_version=1.7-BD-00&not_valid_token=0&metrics=<METRICS_JSON>&hw_version_2=<HW_VERSION_2>&timestamp=<TIMESTAMP>&api_signature=262&prehash=<PREHASH>&JsHttpRequest=1-xml HTTP/1.1
Authorization: Bearer <TOKEN_1>
```

**2. Live link resolution and companion state (`itv/create_link` + `itv/set_last_id`)**

```http
GET /stalker_portal/server/load.php?type=itv&action=create_link&cmd=ffrt%20http%3A%2F%2F%2Fch%2F<CHANNEL_CMD_ID>&series=&forced_storage=0&disable_ad=0&download=0&force_ch_link_check=0&JsHttpRequest=1-xml HTTP/1.1
Authorization: Bearer <TOKEN_1>
```

```json
{"js":{"id":"<CHANNEL_ID>","cmd":"https://media.example.invalid/<STREAM_PATH>.m3u8?token=<PLAYBACK_TOKEN>","streamer_id":"<STREAMER_ID_INT>","link_id":"<LINK_ID_INT>","load":"<LOAD_INT>","error":""},"text":"<OMITTED>"}
```

```http
GET /stalker_portal/server/load.php?type=itv&action=set_last_id&id=<CHANNEL_ID>&JsHttpRequest=1-xml HTTP/1.1
Authorization: Bearer <TOKEN_1>
```

**3. Series playback and stop teardown (`vod/get_ordered_list` -> `vod/create_link` -> `vod/del_link` + `vod/set_not_ended`)**

```http
GET /stalker_portal/server/load.php?type=vod&action=get_ordered_list&movie_id=<MOVIE_ID>&season_id=<SEASON_ID>&episode_id=<EPISODE_ID>&category=*&fav=0&sortby=added&hd=0&not_ended=0&p=1&JsHttpRequest=1-xml&row=0 HTTP/1.1
GET /stalker_portal/server/load.php?type=vod&action=create_link&cmd=%2Fmedia%2Ffile_<FILE_ID>.mpg&series=1&forced_storage=&disable_ad=0&download=0&force_ch_link_check=0&JsHttpRequest=1-xml HTTP/1.1
```

```json
{"js":{"id":"<VOD_LINK_ID_INT>","cmd":"ffmpeg http://media.example.invalid/<MEDIA_PATH>.mp4?st=<PLAYBACK_TOKEN>&e=<OPAQUE_E>","storage_id":"<STORAGE_ID>","load":"<LOAD_NUMBER>","error":"","from_cache":"<BOOL>","subtitles":[]},"text":"<OMITTED>"}
```

```http
GET /stalker_portal/server/load.php?type=vod&action=del_link&item=<ITEM>&e=<OPAQUE_E>&JsHttpRequest=1-xml HTTP/1.1
GET /stalker_portal/server/load.php?type=vod&action=set_not_ended&video_id=<MOVIE_ID>&series=1&end_time=<END_TIME>&file_id=<FILE_ID>&JsHttpRequest=1-xml HTTP/1.1
```

### List envelope
```json
{"js":{"total_items":"<COUNT>","max_page_items":14,"selected_item":0,"cur_page":0,"data":[]},"text":"<OMITTED>"}
```
Illustrative structure, not a literal captured response. `total_items` may be string or integer. `p` is request pagination; `cur_page` is not a reliable echo (StbEmu saw `cur_page=2` when requesting `itv/get_ordered_list` with `p=0`, and `cur_page=0` on `itv/get_all_channels` and `vod/get_ordered_list` with `p=1`). Respect `total_items`, returned row count and explicit requested page; do not use `cur_page` as the only completion signal.

### Observed record schemas
The following are field names and observed JSON types, derived from the baseline. Optionality/requiredness is not established. Values are not included.

**stb/handshake** (1 object observations, not unique records)

`token` (string), `random` (string), `not_valid` (integer)

**stb/get_profile** (1 object observations, not unique records)

`id` (string), `name` (string), `sname` (string), `pass` (string), `parent_password` (string), `bright` (string), `contrast` (string), `saturation` (string), `aspect` (string), `video_out` (string), `volume` (string), `playback_buffer_bytes` (string), `playback_buffer_size` (string), `audio_out` (string), `mac` (string), `ip` (string), `ls` (string), `version` (string), `lang` (string), `locale` (string), `city_id` (string), `status` (string), `hd` (string), `main_notify` (string), `fav_itv_on` (string), `now_playing_start` (string), `now_playing_type` (string), `now_playing_content` (string), `additional_services_on` (string), `time_last_play_tv` (string), `time_last_play_video` (string), `operator_id` (string), `storage_name` (string), `hd_content` (string), `image_version` (string), `last_change_status` (string), `last_start` (string), `last_active` (string), `keep_alive` (string), `playback_limit` (integer), `screensaver_delay` (string), `phone` (string), `tv_quality` (string), `fname` (string), `login` (string), `password` (string), `stb_type` (string), `num_banks` (string), `tariff_plan_id` (string), `comment` (string), `now_playing_link_id` (string), `now_playing_streamer_id` (string), `just_started` (string), `last_watchdog` (string), `created` (string), `country` (string), `plasma_saving` (string), `ts_enabled` (string), `ts_enable_icon` (string), `ts_path` (string), `ts_max_length` (string), `ts_buffer_use` (string), `ts_action_on_exit` (string), `ts_delay` (string), `video_clock` (string), `verified` (string), `hdmi_event_reaction` (integer), `pri_audio_lang` (string), `sec_audio_lang` (string), `pri_subtitle_lang` (string), `sec_subtitle_lang` (string), `subtitle_color` (string), `subtitle_size` (string), `show_after_loading` (string), `play_in_preview_by_ok` (null), `hw_version` (string), `openweathermap_city_id` (string), `theme` (string), `settings_password` (string), `expire_billing_date` (string), `reseller_id` (null), `account_balance` (string), `client_type` (string), `hw_version_2` (string), `blocked` (string), `units` (string), `tariff_expired_date` (string), `tariff_id_instead_expired` (string), `activation_code_auto_issue` (string), `clock_format` (null), `last_change_ip` (string), `storages` (object), `last_itv_id` (integer), `updated` (null), `rtsp_type` (string), `rtsp_flags` (string), `stb_lang` (string), `display_menu_after_loading` (string), `record_max_length` (integer), `web_proxy_host` (string), `web_proxy_port` (string), `web_proxy_user` (string), `web_proxy_pass` (string), `web_proxy_exclude_list` (string), `update_url` (string), `demo_video_url` (string), `tv_quality_filter` (string), `test_download_url` (string), `is_moderator` (boolean), `watchdog_timeout` (string), `timeslot_ratio` (number), `timeslot` (number), `kinopoisk_rating` (string), `enable_tariff_plans` (string), `enable_buffering_indication` (string), `default_timezone` (string), `default_locale` (string), `allowed_stb_types` (array), `allowed_stb_types_for_local_recording` (array), `strict_stb_type_check` (string), `cas_type` (integer), `cas_params` (null), `cas_web_params` (null), `cas_additional_params` (array), `cas_hw_descrambling` (integer), `cas_ini_file` (string), `logarithm_volume_control` (string), `allow_subscription_from_stb` (string), `deny_720p_gmode_on_mag200` (string), `enable_arrow_keys_setpos` (string), `show_purchased_filter` (string), `timezone_diff` (integer), `enable_connection_problem_indication` (string), `invert_channel_switch_direction` (string), `play_in_preview_only_by_ok` (boolean), `enable_stream_error_logging` (string), `always_enabled_subtitles` (string), `enable_service_button` (string), `enable_setting_access_by_pass` (string), `show_tv_channel_logo` (string), `tv_archive_continued` (string), `plasma_saving_timeout` (string), `show_tv_only_hd_filter_option` (string), `tv_playback_retry_limit` (string), `fading_tv_retry_timeout` (string), `epg_update_time_range` (number), `store_auth_data_on_stb` (boolean), `account_page_by_password` (string), `tester` (boolean), `show_channel_logo_in_preview` (string), `enable_stream_losses_logging` (string), `external_payment_page_url` (string), `max_local_recordings` (string), `tv_channel_default_aspect` (string), `default_led_level` (string), `standby_led_level` (string), `show_version_in_main_menu` (string), `check_ssl_certificate` (integer), `disable_youtube_for_mag200` (string), `hls_fast_start` (string), `auth_access` (boolean), `epg_data_block_period_for_stb` (string), `standby_on_hdmi_off` (string), `force_ch_link_check` (string), `stb_ntp_server` (string), `overwrite_stb_ntp_server` (string), `hide_tv_genres_in_fullscreen` (null), `advert` (null)

**itv/get_all_fav_channels** (54 object observations, not unique records)

`id` (string), `name` (string), `number` (string), `censored` (string), `cmd` (string), `cost` (string), `count` (string), `status` (string), `tv_genre_id` (string), `base_ch` (string), `hd` (string), `xmltv_id` (string), `service_id` (string), `bonus_ch` (string), `volume_correction` (string), `use_http_tmp_link` (string), `mc_cmd` (string), `enable_tv_archive` (integer), `wowza_tmp_link` (integer), `wowza_dvr` (string), `monitoring_status` (string), `monitoring_status_updated` (null), `enable_monitoring` (string), `enable_wowza_load_balancing` (string), `cmd_1` (string), `cmd_2` (string), `cmd_3` (string), `logo` (string), `correct_time` (string), `allow_pvr` (string), `allow_local_pvr` (string), `modified` (string), `allow_local_timeshift` (string), `nginx_secure_link` (string), `tv_archive_duration` (string), `flussonic_dvr` (string), `locked` (string), `added` (null/string), `nimble_dvr` (string), `languages` (string), `tv_archive_type` (string), `lock` (integer), `fav` (integer), `archive` (integer), `genres_str` (string), `epg` (array), `open` (integer), `pvr` (integer), `cur_playing` (string), `cmds` (array), `use_load_balancing` (integer)

**itv/get_all_channels** (1,998 object observations, not unique records)

`id` (string), `name` (string), `number` (string), `censored` (string), `cmd` (string), `cost` (string), `count` (string), `status` (string), `tv_genre_id` (string), `base_ch` (string), `hd` (string), `xmltv_id` (string), `service_id` (string), `bonus_ch` (string), `volume_correction` (string), `use_http_tmp_link` (integer/string), `mc_cmd` (string), `enable_tv_archive` (integer), `wowza_tmp_link` (integer), `wowza_dvr` (string), `monitoring_status` (string), `monitoring_status_updated` (null), `enable_monitoring` (string), `enable_wowza_load_balancing` (string), `cmd_1` (string), `cmd_2` (string), `cmd_3` (string), `logo` (string), `correct_time` (string), `allow_pvr` (string), `allow_local_pvr` (string), `modified` (string), `allow_local_timeshift` (string), `nginx_secure_link` (string), `tv_archive_duration` (string), `flussonic_dvr` (string), `locked` (string), `added` (null/string), `nimble_dvr` (string), `languages` (string), `tv_archive_type` (string), `lock` (integer), `fav` (integer), `archive` (integer), `genres_str` (string), `epg` (array), `open` (integer), `pvr` (integer), `cur_playing` (string), `cmds` (array), `use_load_balancing` (integer)

**Bulk EPG program** (7,643 object observations, not unique records)

`id` (string), `ch_id` (string), `time` (string), `time_to` (string), `duration` (string), `name` (string), `descr` (string), `real_id` (string), `category` (string), `director` (string), `actor` (string), `start_timestamp` (string), `stop_timestamp` (string), `t_time` (string), `t_time_to` (string), `display_duration` (integer/string), `larr` (integer), `rarr` (integer), `mark_rec` (integer), `mark_memo` (integer), `mark_archive` (integer), `on_date` (string)

**itv/get_genres** (28 object observations, not unique records)

`id` (string), `title` (string), `alias` (string), `censored` (integer), `number` (string), `modified` (string)

**itv/get_ordered_list** (14 object observations, not unique records)

`id` (string), `name` (string), `number` (string), `censored` (string), `cmd` (string), `cost` (string), `count` (string), `status` (string), `tv_genre_id` (string), `base_ch` (string), `hd` (string), `xmltv_id` (string), `service_id` (string), `bonus_ch` (string), `volume_correction` (string), `use_http_tmp_link` (string), `mc_cmd` (string), `enable_tv_archive` (integer), `wowza_tmp_link` (integer), `wowza_dvr` (string), `monitoring_status` (string), `monitoring_status_updated` (null), `enable_monitoring` (string), `enable_wowza_load_balancing` (string), `cmd_1` (string), `cmd_2` (string), `cmd_3` (string), `logo` (string), `correct_time` (string), `allow_pvr` (string), `allow_local_pvr` (string), `modified` (string), `allow_local_timeshift` (string), `nginx_secure_link` (string), `tv_archive_duration` (string), `flussonic_dvr` (string), `locked` (string), `added` (null/string), `nimble_dvr` (string), `languages` (string), `tv_archive_type` (string), `lock` (integer), `fav` (integer), `archive` (integer), `genres_str` (string), `epg` (array), `open` (integer), `pvr` (integer), `cur_playing` (string), `cmds` (array), `use_load_balancing` (integer)

**vod/get_categories** (46 object observations, not unique records)

`id` (string), `title` (string), `alias` (string), `censored` (integer)

**audioclub/get_categories** (5 object observations, not unique records)

`alias` (string), `title` (string)

**radio/get_ordered_list** (23 object observations, not unique records)

`id` (string), `name` (string), `number` (string), `cmd` (string), `count` (string), `status` (string), `volume_correction` (string), `enable_monitoring` (string), `monitoring_status` (string), `monitoring_status_updated` (null/string), `fav` (integer), `error` (string), `open` (integer), `radio` (boolean), `page` (integer)

**course/get_data item (`js.data[]`, inside `js` with `title` and `data`)** (3 object observations, not unique records)

`code` (string), `currency` (string), `value` (number), `diff` (string), `trend` (integer)

**itv/create_link** (5 object observations, not unique records)

`id` (string), `cmd` (string), `streamer_id` (integer), `link_id` (integer), `load` (integer), `error` (string)

**vod/get_years** (102 object observations, not unique records)

`id` (string), `title` (string)

**vod/get_abc** (27 object observations, not unique records)

`id` (string), `title` (string)

**vod/get_genres_by_category_alias** (44 object observations, not unique records)

`id` (string), `title` (string)

**VOD catalog item (movie or series)** (28 object observations, not unique records)

`id` (string), `owner` (string), `name` (string), `old_name` (string), `o_name` (string), `fname` (string), `description` (string), `pic` (string), `cost` (string), `time` (string), `file` (string), `path` (string), `protocol` (string), `rtsp_url` (string), `censored` (string), `series` (array), `volume_correction` (string), `category_id` (string), `genre_id` (string), `genre_id_1` (string), `genre_id_2` (string), `genre_id_3` (string), `genre_id_4` (string), `cat_genre_id_1` (string), `cat_genre_id_2` (string), `cat_genre_id_3` (string), `cat_genre_id_4` (string), `director` (string), `actors` (string), `year` (string), `accessed` (string), `status` (string), `disable_for_hd_devices` (string), `added` (string), `admin_id` (string), `count` (string), `count_first_0_5` (string), `count_second_0_5` (string), `vote_sound_good` (string), `vote_sound_bad` (string), `vote_video_good` (string), `vote_video_bad` (string), `rate` (null/string), `last_rate_update` (null/string), `last_played` (string), `for_sd_stb` (string), `kinopoisk_id` (string), `rating_kinopoisk` (integer), `rating_count_kinopoisk` (string), `rating_imdb` (integer), `rating_count_imdb` (string), `rating_last_update` (string), `age` (string), `rating_mpaa` (string), `high_quality` (string), `comments` (string), `low_quality` (integer), `country` (string), `is_series` (string), `year_end` (string), `autocomplete_provider` (string), `screenshots` (string), `is_movie` (boolean), `lock` (integer), `fav` (integer), `for_rent` (integer), `has_files` (integer), `screenshot_uri` (string), `genres_str` (string), `cmd` (string), `today` (string)

**is_season** (5 object observations, not unique records)

`id` (string), `video_id` (string), `season_number` (string), `season_name` (string), `season_original_name` (string), `season_series` (string), `date_add` (string), `date_modify` (string), `screenshots` (null), `name` (string), `is_season` (boolean)

**is_episode** (56 object observations, not unique records)

`id` (string), `season_id` (string), `series_number` (string), `series_name` (string), `series_original_name` (string), `series_files` (string), `date_add` (string), `date_modify` (string), `screenshots` (null), `name` (string), `is_episode` (boolean), `series` (array)

**is_file** (2 object observations, not unique records)

`id` (string), `video_id` (string), `series_id` (string), `file_type` (string), `protocol` (string), `url` (string), `file_name` (string), `languages` (string), `quality` (string), `volume_level` (string), `accessed` (string), `status` (string), `date_add` (string), `date_modify` (string), `tmp_link_type` (null), `screenshots` (null), `for_rent` (integer), `name` (string), `is_file` (boolean), `cmd` (string)

**vod/create_link** (2 object observations, not unique records)

`id` (integer), `cmd` (string), `storage_id` (string), `load` (number), `error` (string), `from_cache` (boolean), `subtitles` (array)

## 5. Complete observed portal request inventory

Each row is a distinct parameter-key variant. `type`, `action`, and `JsHttpRequest=1-xml` are implicit in every row. Values shown in braces are alternatives across observed requests, not necessarily freely combinable. `(empty)` means a present, empty query value. Parameter absence is different from an empty value. Counts are paired baseline requests.

| `type/action` | Additional decoded parameters | Count | `js` shape |
|---|---|---:|---|
| `account_info/get_agreement_info` | — | 1 | str (1) |
| `account_info/get_demo_video_parts` | — | 1 | str (1) |
| `account_info/get_main_info` | — | 1 | object (1) |
| `account_info/get_payment_info` | — | 1 | str (1) |
| `account_info/get_terms_info` | — | 1 | str (1) |
| `audioclub/get_categories` | — | 1 | array of objects (1) |
| `course/get_data` | — | 1 | object with data array (1) |
| `downloads/get_all` | — | 1 | str (1) |
| `downloads/save` | `downloads=<DOWNLOADS_JSON>` | 1 | int (1) |
| `itv/create_link` | `cmd=<COMMAND>&series=(empty)&forced_storage=0&disable_ad=0&download=0&force_ch_link_check=0` | 5 | object (5) |
| `itv/get_all_channels` | `force_ch_link_check=(empty)` | 1 | paged object (1) |
| `itv/get_all_fav_channels` | `fav=1&force_ch_link_check=(empty)` | 1 | paged object (1) |
| `itv/get_epg_info` | `period=5` | 1 | object with data map (1) |
| `itv/get_fav_ids` | `force_ch_link_check=(empty)` | 1 | array of str (1) |
| `itv/get_genres` | — | 1 | array of objects (1) |
| `itv/get_ordered_list` | `sortby=fav&fav=1&hd=0&p=0` | 1 | paged object (1) |
| `itv/get_short_epg` | `ch_id=<CHANNEL_ID>&size=10` | 2 | array (empty) (2) |
| `itv/set_fav_status` | `fav_itv_on=1` | 4 | object (4) |
| `itv/set_last_id` | `id=<ID>` | 5 | true (5) |
| `karaoke/get_all_fav_karaoke` | `fav=1` | 1 | paged object (1) |
| `karaoke/get_fav_ids` | — | 1 | array (empty) (1) |
| `media_favorites/get_all` | — | 1 | str (1) |
| `radio/get_all_fav_radio` | `fav=1` | 1 | paged object (1) |
| `radio/get_fav_ids` | — | 1 | array (empty) (1) |
| `radio/get_ordered_list` | `all=1` | 1 | paged object (1) |
| `remote_pvr/get_active_recordings` | — | 1 | array (empty) (1) |
| `stb/get_ad` | `video_mode=1080p60` | 1 | false (1) |
| `stb/get_localization` | — | 1 | object (1) |
| `stb/get_modules` | — | 1 | object (1) |
| `stb/get_preload_images` | `gmode=<GMODE>` | 1 | array of str (1) |
| `stb/get_profile` | `hd=1&ver=<VERSION_STRING>&num_banks=2&sn=<SERIAL>&stb_type=MAG520&client_type=STB&image_version=<IMAGE_VERSION>&video_out=hdmi&device_id=<DEVICE_ID>&device_id2=<DEVICE_ID2>&signature=<SIGNATURE>&auth_second_step=1&hw_version=<HW_VERSION>&not_valid_token=0&metrics=<METRICS_JSON>&hw_version_2=<HW_VERSION_2>&timestamp=<TIMESTAMP>&api_signature=<API_SIGNATURE>&prehash=<PREHASH>` | 1 | object (1) |
| `stb/get_tv_aspects` | — | 1 | array (empty) (1) |
| `stb/get_types_list` | — | 1 | object (1) |
| `stb/handshake` | `token=(empty)&prehash=<PREHASH>` | 1 | object (1) |
| `stb/log` | `real_action=stop&param=(empty)&content_id=<CONTENT_ID>&tmp_type={0, 1, 2}` | 7 | int (7) |
| `stb/log` | `real_action=play&param=<PARAM>&content_id=<CONTENT_ID>&tmp_type=1&streamer_id=<STREAMER_ID>&link_id=<LINK_ID>&ch_id=<CHANNEL_ID>` | 5 | int (5) |
| `stb/log` | `real_action=play&param=<PARAM>&content_id=<CONTENT_ID>&tmp_type=2&id=<ID>&cmd=<COMMAND>&e=<OPAQUE_VALUE>&storage_id=<STORAGE_ID>&load=<LOAD>&error=(empty)&from_cache=<FROM_CACHE>&subtitles=(empty)` | 2 | int (2) |
| `tvreminder/get_all_active` | — | 1 | array (empty) (1) |
| `vod/create_link` | `cmd=<COMMAND>&series=1&forced_storage=(empty)&disable_ad=0&download=0&force_ch_link_check=0` | 2 | object (2) |
| `vod/del_link` | `item=<ITEM>&e=<OPAQUE_VALUE>` | 2 | false (2) |
| `vod/get_abc` | — | 1 | array of objects (1) |
| `vod/get_categories` | — | 1 | array of objects (1) |
| `vod/get_genres_by_category_alias` | `cat_alias=*` | 1 | array of objects (1) |
| `vod/get_ordered_list` | `movie_id={0, <MOVIE_ID>}&season_id={0, <SEASON_ID>}&episode_id={0, <EPISODE_ID>}&category=*&fav=0&sortby=added&hd=0&not_ended=0&p=1` | 4 | paged object (4) |
| `vod/get_ordered_list` | `movie_id={0, <MOVIE_ID>}&season_id={0, <SEASON_ID>}&episode_id={0, <EPISODE_ID>}&category=*&fav=0&sortby=added&hd=0&not_ended=0&p=1` (on wire, `row={0, 5}` appears after `JsHttpRequest=1-xml`) | 9 | paged object (9) |
| `vod/get_years` | `category=*` | 1 | array of objects (1) |
| `vod/set_not_ended` | `video_id=<VIDEO_ID>&series=1&end_time=<END_TIME>&file_id=<FILE_ID>` | 2 | true (2) |
| `watchdog/get_events` | `cur_play_type=0&event_active_id=0&init={0, 1}` | 2 | object with data map (2) |
| `weather/get_current` | — | 1 | false (1) |

## 6. Timing and concurrency

| Action family | Calls | Median header interval | Peak overlapping requests | TCP flows used |
|---|---:|---:|---:|---:|
| All portal | 87 | 223 ms | 7 | 8 |
| VOD list | 13 | 222 ms | 1 | 1 |
| Live link | 5 | 214 ms | 1 | 3 |

Concurrency is overlap until the first response header, a lower-bound indicator of simultaneous outstanding work; it is not the configured worker limit or proof of independent portal sessions. Timings include network latency.

## 7. Inferred Media Hub strategies (not observed protocol requirements)

The items below are **inferred implementation strategies** derived from the observations in §§1–6, not protocol mandates proven by the capture:

- **Inferred strategy — bulk live acquisition with separate cache TTLs:** Bulk live catalog (`itv/get_all_channels`) and bulk EPG (`itv/get_epg_info`) avoid one-call-per-channel startup overhead; cache both with independent refresh policies.
- **Inferred strategy — on-demand VOD/series pagination:** The captured StbEmu VOD trace is page-limited (`p=1` only) with no evidence of full-catalog scanning or server-side text search; fetch VOD/season/episode/file metadata on demand.
- **Inferred strategy — isolate playback from background/telemetry calls:** Separate interactive playback link resolution from background catalog/watchdog work, and treat `itv/set_last_id`, `itv/set_fav_status`, `stb/log`, `vod/del_link`, and `vod/set_not_ended` as optional state/telemetry operations rather than universal playback prerequisites unless required by a specific portal.

For both clients, verify portal-specific behavior on an authorized test account. Avoid logging credentials or raw `cmd`/profile payloads. Respect Media Hub privacy policy independently of the captured clients.
