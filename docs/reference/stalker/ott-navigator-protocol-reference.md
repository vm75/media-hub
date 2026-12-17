# OTT Navigator — anonymized Stalker protocol reference

## 1. Scope and capture evidence

- Source: `ottnav_baseline.pcap` and `ottnav_http_only.pcap` (request cross-check only). Raw PCAPs remain private and untracked.
- Capture context and client metadata: OTT Navigator (`studio.scillarium.ottnavigator`) captured on Chromecast with Google TV (Android 14, `armeabi-v7a`) via PCAPdroid local VPN without TLS decryption. The OTT Navigator app version itself is not exposed in cleartext traffic. On the wire, the client advertises emulated STB strings: `User-Agent` `MAG200 stbapp ver: 2 rev: 250`, `X-User-Agent: Model: MAG520; Link: WiFi`, `ver` (`ImageDescription: generic; ImageDate: Fri Jan 15 15:20:44 EET 2016; PORTAL version: 5.1.0; API Version: JS API version: 328; STB API version: 134; Player Engine version: 0x566`), `image_version=218`, `hw_version=1.7-BD-00`, `client_type=STB`, and `api_signature=263`. These are client-supplied emulation strings, not proof of portal or app internals.
- Capture scenario: startup authentication and catalog scan, live TV genre/channel/EPG browsing, live channel switching (HLS HTTP/HTTPS), VOD category pagination, series/season/episode/file drill-down, and VOD MP4 playback (alongside non-portal HTTPS/301 update-like traffic; no separate user-action script exists, so UI-triggered vs background work is inferred only where noted).
- Baseline duration: approximately 186 seconds (`186.117 s`); 688 reconstructed HTTP requests and responses each, including 609 paired portal GET requests.
- HTTP-only capture: 676 HTTP requests, 225 recoverable HTTP responses; all 609 portal request counts match the baseline. It is not a separate workload and must not be added to baseline totals.
- Method: raw-IP PCAP parsing, TCP sequence reassembly with retransmission overlap removal, HTTP/1.x framing, chunked decoding and JSON parsing. Requests paired with responses in stream order. Timing uses first observed request/response header bytes, not complete body transfer.
- Privacy: hosts, addresses, cookies, MACs, credentials, tokens, signatures, actual IDs, account values, media titles, descriptions, exact timestamps and stream URLs are omitted or replaced with consistent synthetic placeholders. Aggregate sizes/counts and protocol constants are retained. The examples are not replayable credentials.
- Scope is observational, not an official specification: unobserved actions, requirements, signature computation, caching persistence and client internals cannot be established. No external sources used. Inferred Media Hub strategies are isolated in §7 (and explicitly labeled wherever mentioned earlier).

## 2. Transport and session

All observed portal API calls use HTTP/1.1 GET to `/stalker_portal/server/load.php`. Query parameters below are URL-decoded for readability; encode each value when sending. `JsHttpRequest=1-xml` occurs on every observed portal request. The actual portal origin is replaced by `http://portal.example.invalid`.

```http
GET /stalker_portal/server/load.php?type=itv&action=get_all_channels&JsHttpRequest=1-xml HTTP/1.1
User-Agent: Mozilla/5.0 (QtEmbedded; U; Linux; C) AppleWebKit/533.3 (KHTML, like Gecko) MAG200 stbapp ver: 2 rev: 250 Safari/533.3
X-User-Agent: Model: MAG520; Link: WiFi
Referer: http://portal.example.invalid/stalker_portal/c/
Cookie: mac=<MAC>; stb_lang=<LANG>; timezone=<TIMEZONE>
Authorization: Bearer <TOKEN_1>
Accept: */*
Host: portal.example.invalid
Connection: Keep-Alive
Accept-Encoding: gzip
```

Headers above are shown in their observed wire order (`Cookie` carries literal colon-separated `<MAC>`, `stb_lang=en`, and `timezone=GMT` on the wire). OTT Navigator omits `Authorization` on all 62 handshakes; all 547 other portal requests carry a Bearer token.

All 609 paired portal API responses were HTTP 200, `application/json`, and contained the envelope `{"js": ..., "text": ...}`. Content-Length (224 responses) and chunked transfer framing (385 responses) both occur. HTTP success does not establish action success: `js` may be `false`, empty (`[]`), scalar (`string`), array, or object. Non-portal HTTP responses in the baseline included `302` (root portal redirect to `/stalker_portal/c/index.html`), `200`/`206` (clear media fetches), `301` (non-portal app/distribution redirects), and `404` (`/dial/ecp_SCPD.xml`).

### Authentication sequence (observed)

1. Initial `stb/handshake` (`~0.49 s`) with `token=` (empty) and no `Authorization` header returns `token: "<TOKEN_1>"`, `random: "<RANDOM_1>"`, and `not_valid: 0`.
2. `stb/get_profile` (`~0.70 s`) sends `Authorization: Bearer <TOKEN_1>`.
3. Authenticated catalog/EPG/playback calls carry `Authorization: Bearer <TOKEN_1>`. Warm `stb/handshake` calls omit `Authorization` and pass `token=<TOKEN_1>`; 59 warm responses across the capture echo the presented token and omit `not_valid`.
4. At `~45.5 s`, one warm `stb/handshake` presenting `token=<TOKEN_1>` receives a delayed response `~60.3 s` later (`~105.8 s`) containing a new `token: "<TOKEN_3>"` and `not_valid: 0`; `<TOKEN_3>` does not appear on subsequent captured requests.
5. At `~75.7 s`, `GET /` receives `302` to `/stalker_portal/c/index.html`, followed at `~76.1 s` by a second blank `stb/handshake` (`token=`) returning `token: "<TOKEN_2>"`, `random: "<RANDOM_2>"`, and `not_valid: 0`. Subsequent `stb/get_profile` and API calls switch to `Authorization: Bearer <TOKEN_2>` (and subsequent warm handshakes present/echo `<TOKEN_2>`).

**Observation boundary:** Repeated handshakes and profile fetches are observed, not proven necessary before every request or caused by token expiry. Why `<TOKEN_3>` was issued after `~60.3 s` or what triggered the `<TOKEN_2>` re-initialization cannot be determined from the capture.

The profile query includes `metrics` (JSON object with keys `mac`, `sn`, `model`, `type`, `uid`, `random`, where `type` is `"STB"`, `model` is `"MAG520"`, `uid` is `""`, and the first profile's `metrics.random` differs from `<RANDOM_1>`), model/firmware and device identification fields. See complete query variants in §5. Values and derivation of identity/signature material are deliberately not supplied. Profile data can contain passwords and account information: never log raw responses.

## 3. Observed workflows

### Startup and catalog scanning
- ~0.5 s: handshake, then profile; ~1.2–1.6 s: live genres, VOD categories, account information, bulk channel list and first VOD page.
- By ~3.3 s: requests for page 1 across 45 distinct VOD categories (`category=<CATEGORY_ID>&genre=*&p=1`). The `vod/get_categories` response contained 46 entries (45 numeric category IDs plus `*`). **Observation vs inference:** this is observed evidence of concurrent first-page probing across listed categories, not proof of a complete global catalog preload.
- One category was fetched over pages 1–91, with page 1 fetched at startup and repeated when scanning pages 1–91; 92 requests returned 1,280 rows including the repeated page (1,266 total advertised items). The last page contained 6 rows. Requests were issued in ascending page order, while responses across concurrent TCP connections sometimes completed out of page order (e.g., page 4 before page 3).
- Two later genre expansions fetched genre-specific first pages; one category was also requested with `sortby=added`, pages 1–3 (`3` requests, alongside `sortby=added` in the 4 series/season drill-down calls).
- `series/get_categories` returned `js:false` on all 6 attempts. Series navigation succeeded through `vod/get_ordered_list`.

### EPG and live playback
- `itv/get_epg_info&period=24` returned a map of 2,045 channel keys, ~11.8 MB decoded body.
- Five `epg/get_epg_for_channels_on_period` requests with `from`, `to`, `channels_ids` returned `js:false`.
- 233 `epg/get_all_program_for_ch` calls were issued in ~15 s; 174 nonempty arrays and 59 empty arrays. **Observation vs inference:** this succession after five `js:false` responses is observed fallback-like ordering, not proof of OTT Navigator's internal fallback logic.
- 58 `itv/create_link` calls were seen, but a link request alone does not prove a user watched the channel.

### Season, episode and file traversal
- `vod/get_ordered_list` with `movie_id=<MOVIE_ID>&season_id=0&episode_id=0` returns seasons (`is_season` rows). With `season_id=<SEASON_ID>` and `episode_id=0`, it returns episodes (`is_episode` rows). With `<MOVIE_ID>`, `<SEASON_ID>`, and `<EPISODE_ID>`, it returns file records (`is_file` rows).
- The two file lookups omit category, sort, and page; the four season/episode requests include `category=<CATEGORY_ID>`, `genre=*`, `fav=0`, `sortby=added`, `not_ended=0`, `hd=0`, `p=1`.
- Two VOD `create_link` requests follow file lookups; no VOD history write (`vod/del_link` or `vod/set_not_ended`) is observed.

### Playback transport
- Live `itv/create_link` sends a catalog command shaped `ffrt http:///ch/<CHANNEL_CMD_ID>`; response `js.cmd` is a bare playback URL (`39` HTTPS, `19` HTTP). VOD `vod/create_link` sends `/media/file_<FILE_ID>.mpg` and returns `js.cmd` shaped `ffmpeg <PLAYBACK_URL>` (`2` HTTP). Treat the returned link as opaque; do not reconstruct it from IDs.
- Baseline includes clear HLS master/media playlists and `video/MP2T` segments (188-byte sync spacing), plus MP4 `200` full and `206` ranged responses (no `If-Range` observed on these OTT examples; Lavf-style `Accept-Encoding: identity` / `Icy-MetaData: 1` with MAG UA). Sampled clear media GETs omit portal `Cookie` and `Authorization` headers. Some media bodies are incomplete at capture boundaries. No claim is made that all playback is HLS, that every generated link was consumed, or that any specific catch-up URL grammar was established.

## 4. Response contracts

### Sanitized lifecycle message fixtures (illustrative sequences)

The sanitized HTTP messages below are illustrative structures preserving observed sequence, parameter order, status codes, and response shapes using consistent synthetic identifiers (`<TOKEN_1>`, `<RANDOM_1>`, `<CATEGORY_ID>`, `<MOVIE_ID>`, `<SEASON_ID>`, `<EPISODE_ID>`, `<FILE_ID>`, `<CHANNEL_ID>`, `<CHANNEL_CMD_ID>`). Fields shown as `"<...>"` in numeric or boolean positions represent JSON numbers (`<INT>`, `<NUMBER>`) or booleans (`<BOOL>`) per the schemas below.

**1. Session initialization (`stb/handshake` -> `stb/get_profile`)**

```http
GET /stalker_portal/server/load.php?type=stb&action=handshake&token=&JsHttpRequest=1-xml HTTP/1.1
...
Cookie: mac=<MAC>; stb_lang=en; timezone=GMT
```

```json
{"js":{"token":"<TOKEN_1>","random":"<RANDOM_1>","not_valid":0},"text":"<OMITTED>"}
```

```http
GET /stalker_portal/server/load.php?type=stb&action=get_profile&hd=1&ver=<VERSION_STRING>&num_banks=2&sn=<SERIAL>&stb_type=MAG520&image_version=218&video_out=hdmi&device_id=<DEVICE_ID>&device_id2=<DEVICE_ID2>&signature=<SIGNATURE>&auth_second_step=1&hw_version=1.7-BD-00&not_valid_token=0&client_type=STB&hw_version_2=<HW_VERSION_2>&timestamp=<TIMESTAMP>&api_signature=263&metrics=<METRICS_JSON>&JsHttpRequest=1-xml HTTP/1.1
Authorization: Bearer <TOKEN_1>
```

**2. Live link resolution (`itv/create_link`)**

```http
GET /stalker_portal/server/load.php?type=itv&action=create_link&cmd=ffrt%20http%3A%2F%2F%2Fch%2F<CHANNEL_CMD_ID>&JsHttpRequest=1-xml HTTP/1.1
Authorization: Bearer <TOKEN_1>
```

```json
{"js":{"id":"<CHANNEL_ID>","cmd":"https://media.example.invalid/<STREAM_PATH>.m3u8?token=<PLAYBACK_TOKEN>","streamer_id":"<STREAMER_ID_INT>","link_id":"<LINK_ID_INT>","load":"<LOAD_INT>","error":""},"text":"<OMITTED>"}
```

**3. Series drill-down and VOD playback (`vod/get_ordered_list` -> `vod/create_link`)**

```http
GET /stalker_portal/server/load.php?type=vod&action=get_ordered_list&movie_id=<MOVIE_ID>&season_id=0&episode_id=0&category=<CATEGORY_ID>&genre=*&fav=0&sortby=added&not_ended=0&hd=0&p=1&JsHttpRequest=1-xml HTTP/1.1
GET /stalker_portal/server/load.php?type=vod&action=get_ordered_list&movie_id=<MOVIE_ID>&season_id=<SEASON_ID>&episode_id=0&category=<CATEGORY_ID>&genre=*&fav=0&sortby=added&not_ended=0&hd=0&p=1&JsHttpRequest=1-xml HTTP/1.1
GET /stalker_portal/server/load.php?type=vod&action=get_ordered_list&movie_id=<MOVIE_ID>&season_id=<SEASON_ID>&episode_id=<EPISODE_ID>&JsHttpRequest=1-xml HTTP/1.1
GET /stalker_portal/server/load.php?type=vod&action=create_link&cmd=%2Fmedia%2Ffile_<FILE_ID>.mpg&series=1&forced_storage=&disable_ad=0&download=0&force_ch_link_check=0&JsHttpRequest=1-xml HTTP/1.1
```

```json
{"js":{"id":"<VOD_LINK_ID_INT>","cmd":"ffmpeg http://media.example.invalid/<MEDIA_PATH>.mp4?st=<PLAYBACK_TOKEN>&e=<EXPIRY>","storage_id":"<STORAGE_ID>","load":"<LOAD_NUMBER>","error":"","from_cache":"<BOOL>","subtitles":[]},"text":"<OMITTED>"}
```

### List envelope
```json
{"js":{"total_items":"<COUNT>","max_page_items":14,"selected_item":0,"cur_page":0,"data":[]},"text":"<OMITTED>"}
```
Illustrative structure, not a literal captured response. `total_items` may be string or integer. `p` is request pagination; `cur_page` is not a reliable echo (OTT Navigator saw zero even at page 91). Respect `total_items`, returned row count and explicit requested page; do not use `cur_page` as the only completion signal.

### Observed record schemas
The following are field names and observed JSON types, derived from the baseline. Optionality/requiredness is not established. Values are not included.

**stb/handshake** (62 object observations, not unique records)

`token` (string), `random` (string), `not_valid` (integer)

**stb/get_profile** (61 object observations, not unique records)

`id` (string), `name` (string), `sname` (string), `pass` (string), `parent_password` (string), `bright` (string), `contrast` (string), `saturation` (string), `aspect` (string), `video_out` (string), `volume` (string), `playback_buffer_bytes` (string), `playback_buffer_size` (string), `audio_out` (string), `mac` (string), `ip` (string), `ls` (string), `version` (string), `lang` (string), `locale` (string), `city_id` (string), `status` (string), `hd` (string), `main_notify` (string), `fav_itv_on` (string), `now_playing_start` (string), `now_playing_type` (string), `now_playing_content` (string), `additional_services_on` (string), `time_last_play_tv` (string), `time_last_play_video` (string), `operator_id` (string), `storage_name` (string), `hd_content` (string), `image_version` (string), `last_change_status` (string), `last_start` (string), `last_active` (string), `keep_alive` (string), `playback_limit` (integer), `screensaver_delay` (string), `phone` (string), `tv_quality` (string), `fname` (string), `login` (string), `password` (string), `stb_type` (string), `num_banks` (string), `tariff_plan_id` (string), `comment` (string), `now_playing_link_id` (string), `now_playing_streamer_id` (string), `just_started` (string), `last_watchdog` (string), `created` (string), `country` (string), `plasma_saving` (string), `ts_enabled` (string), `ts_enable_icon` (string), `ts_path` (string), `ts_max_length` (string), `ts_buffer_use` (string), `ts_action_on_exit` (string), `ts_delay` (string), `video_clock` (string), `verified` (string), `hdmi_event_reaction` (integer), `pri_audio_lang` (string), `sec_audio_lang` (string), `pri_subtitle_lang` (string), `sec_subtitle_lang` (string), `subtitle_color` (string), `subtitle_size` (string), `show_after_loading` (string), `play_in_preview_by_ok` (null), `hw_version` (string), `openweathermap_city_id` (string), `theme` (string), `settings_password` (string), `expire_billing_date` (string), `reseller_id` (null), `account_balance` (string), `client_type` (string), `hw_version_2` (string), `blocked` (string), `units` (string), `tariff_expired_date` (string), `tariff_id_instead_expired` (string), `activation_code_auto_issue` (string), `clock_format` (null), `last_change_ip` (string), `storages` (object), `last_itv_id` (integer), `updated` (null), `rtsp_type` (string), `rtsp_flags` (string), `stb_lang` (string), `display_menu_after_loading` (string), `record_max_length` (integer), `web_proxy_host` (string), `web_proxy_port` (string), `web_proxy_user` (string), `web_proxy_pass` (string), `web_proxy_exclude_list` (string), `update_url` (string), `demo_video_url` (string), `tv_quality_filter` (string), `test_download_url` (string), `is_moderator` (boolean), `watchdog_timeout` (string), `timeslot_ratio` (number), `timeslot` (number), `kinopoisk_rating` (string), `enable_tariff_plans` (string), `enable_buffering_indication` (string), `default_timezone` (string), `default_locale` (string), `allowed_stb_types` (array), `allowed_stb_types_for_local_recording` (array), `strict_stb_type_check` (string), `cas_type` (integer), `cas_params` (null), `cas_web_params` (null), `cas_additional_params` (array), `cas_hw_descrambling` (integer), `cas_ini_file` (string), `logarithm_volume_control` (string), `allow_subscription_from_stb` (string), `deny_720p_gmode_on_mag200` (string), `enable_arrow_keys_setpos` (string), `show_purchased_filter` (string), `timezone_diff` (integer), `enable_connection_problem_indication` (string), `invert_channel_switch_direction` (string), `play_in_preview_only_by_ok` (boolean), `enable_stream_error_logging` (string), `always_enabled_subtitles` (string), `enable_service_button` (string), `enable_setting_access_by_pass` (string), `show_tv_channel_logo` (string), `tv_archive_continued` (string), `plasma_saving_timeout` (string), `show_tv_only_hd_filter_option` (string), `tv_playback_retry_limit` (string), `fading_tv_retry_timeout` (string), `epg_update_time_range` (number), `store_auth_data_on_stb` (boolean), `account_page_by_password` (string), `tester` (boolean), `show_channel_logo_in_preview` (string), `enable_stream_losses_logging` (string), `external_payment_page_url` (string), `max_local_recordings` (string), `tv_channel_default_aspect` (string), `default_led_level` (string), `standby_led_level` (string), `show_version_in_main_menu` (string), `check_ssl_certificate` (integer), `disable_youtube_for_mag200` (string), `hls_fast_start` (string), `auth_access` (boolean), `epg_data_block_period_for_stb` (string), `standby_on_hdmi_off` (string), `force_ch_link_check` (string), `stb_ntp_server` (string), `overwrite_stb_ntp_server` (string), `hide_tv_genres_in_fullscreen` (null), `advert` (null)

**itv/get_genres** (28 object observations, not unique records)

`id` (string), `title` (string), `alias` (string), `censored` (integer), `number` (string), `modified` (string)

**vod/get_categories** (46 object observations, not unique records)

`id` (string), `title` (string), `alias` (string), `censored` (integer)

**VOD catalog item (movie or series)** (2,199 object observations, not unique records)

`id` (string), `owner` (string), `name` (string), `old_name` (string), `o_name` (string), `fname` (string), `description` (null/string), `pic` (string), `cost` (string), `time` (string), `file` (string), `path` (string), `protocol` (string), `rtsp_url` (string), `censored` (string), `series` (array), `volume_correction` (string), `category_id` (string), `genre_id` (string), `genre_id_1` (string), `genre_id_2` (string), `genre_id_3` (string), `genre_id_4` (string), `cat_genre_id_1` (string), `cat_genre_id_2` (string), `cat_genre_id_3` (string), `cat_genre_id_4` (string), `director` (string), `actors` (string), `year` (string), `accessed` (string), `status` (string), `disable_for_hd_devices` (string), `added` (string), `admin_id` (null/string), `count` (string), `count_first_0_5` (string), `count_second_0_5` (string), `vote_sound_good` (string), `vote_sound_bad` (string), `vote_video_good` (string), `vote_video_bad` (string), `rate` (null/string), `last_rate_update` (null/string), `last_played` (null/string), `for_sd_stb` (string), `kinopoisk_id` (string), `rating_kinopoisk` (integer/number), `rating_count_kinopoisk` (string), `rating_imdb` (integer/number), `rating_count_imdb` (string), `rating_last_update` (string), `age` (string), `rating_mpaa` (string), `high_quality` (string), `comments` (null/string), `low_quality` (integer), `country` (string), `is_series` (string), `year_end` (string), `autocomplete_provider` (string), `screenshots` (string), `is_movie` (boolean), `lock` (integer), `fav` (integer), `for_rent` (integer), `has_files` (integer), `screenshot_uri` (boolean/string), `genres_str` (string), `cmd` (string), `yesterday` (string), `week_and_more` (string)

**itv/get_ordered_list** (28 object observations, not unique records)

`id` (string), `name` (string), `number` (string), `censored` (string), `cmd` (string), `cost` (string), `count` (string), `status` (string), `tv_genre_id` (string), `base_ch` (string), `hd` (string), `xmltv_id` (string), `service_id` (string), `bonus_ch` (string), `volume_correction` (string), `use_http_tmp_link` (string), `mc_cmd` (string), `enable_tv_archive` (integer), `wowza_tmp_link` (integer), `wowza_dvr` (string), `monitoring_status` (string), `monitoring_status_updated` (null), `enable_monitoring` (string), `enable_wowza_load_balancing` (string), `cmd_1` (string), `cmd_2` (string), `cmd_3` (string), `logo` (string), `correct_time` (string), `allow_pvr` (string), `allow_local_pvr` (string), `modified` (string), `allow_local_timeshift` (string), `nginx_secure_link` (string), `tv_archive_duration` (string), `flussonic_dvr` (string), `locked` (string), `added` (null/string), `nimble_dvr` (string), `languages` (string), `tv_archive_type` (string), `lock` (integer), `fav` (integer), `archive` (integer), `genres_str` (string), `epg` (array), `open` (integer), `pvr` (integer), `cur_playing` (string), `cmds` (array), `use_load_balancing` (integer)

**radio/get_ordered_list** (23 object observations, not unique records)

`id` (string), `name` (string), `number` (string), `cmd` (string), `count` (string), `status` (string), `volume_correction` (string), `enable_monitoring` (string), `monitoring_status` (string), `monitoring_status_updated` (null/string), `fav` (integer), `error` (string), `open` (integer), `radio` (boolean), `page` (integer)

**itv/get_all_channels** (1,998 object observations, not unique records)

`id` (string), `name` (string), `number` (string), `censored` (string), `cmd` (string), `cost` (string), `count` (string), `status` (string), `tv_genre_id` (string), `base_ch` (string), `hd` (string), `xmltv_id` (string), `service_id` (string), `bonus_ch` (string), `volume_correction` (string), `use_http_tmp_link` (integer/string), `mc_cmd` (string), `enable_tv_archive` (integer), `wowza_tmp_link` (integer), `wowza_dvr` (string), `monitoring_status` (string), `monitoring_status_updated` (null), `enable_monitoring` (string), `enable_wowza_load_balancing` (string), `cmd_1` (string), `cmd_2` (string), `cmd_3` (string), `logo` (string), `correct_time` (string), `allow_pvr` (string), `allow_local_pvr` (string), `modified` (string), `allow_local_timeshift` (string), `nginx_secure_link` (string), `tv_archive_duration` (string), `flussonic_dvr` (string), `locked` (string), `added` (null/string), `nimble_dvr` (string), `languages` (string), `tv_archive_type` (string), `lock` (integer), `fav` (integer), `archive` (integer), `genres_str` (string), `epg` (array), `open` (integer), `pvr` (integer), `cur_playing` (string), `cmds` (array), `use_load_balancing` (integer)

**itv/create_link** (58 object observations, not unique records)

`id` (string), `cmd` (string), `streamer_id` (integer), `link_id` (integer), `load` (integer), `error` (string)

**Bulk EPG program** (25,697 object observations, not unique records)

`id` (string), `ch_id` (string), `time` (string), `time_to` (string), `duration` (string), `name` (string), `descr` (string), `real_id` (string), `category` (string), `director` (string), `actor` (string), `start_timestamp` (string), `stop_timestamp` (string), `t_time` (string), `t_time_to` (string), `display_duration` (integer/string), `larr` (integer), `rarr` (integer), `mark_rec` (integer), `mark_memo` (integer), `mark_archive` (integer), `on_date` (string)

**epg/get_all_program_for_ch** (47,841 object observations, not unique records)

`start_timestamp` (string), `stop_timestamp` (string), `name` (string)

**vod/get_genres_by_category_alias** (25 object observations, not unique records)

`id` (string), `title` (string)

**is_season** (5 object observations, not unique records)

`id` (string), `video_id` (string), `season_number` (string), `season_name` (string), `season_original_name` (null/string), `season_series` (string), `date_add` (string), `date_modify` (string), `screenshots` (null/string), `name` (string), `is_season` (boolean)

**is_episode** (16 object observations, not unique records)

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
| `account_info/get_main_info` | — | 1 | object (1) |
| `account_info/get_payment_info` | — | 1 | str (1) |
| `epg/get_all_program_for_ch` | `ch_id=<CHANNEL_ID>` | 233 | array of objects (174), array (empty) (59) |
| `epg/get_epg_for_channels_on_period` | `from=<FROM>&to=<TO>&channels_ids=<CHANNEL_IDS>` | 5 | false (5) |
| `itv/create_link` | `cmd=<COMMAND>` | 58 | object (58) |
| `itv/get_all_channels` | — | 1 | paged object (1) |
| `itv/get_epg_info` | `period=24` | 1 | object with data map (1) |
| `itv/get_genres` | — | 1 | array of objects (1) |
| `itv/get_ordered_list` | `genre=<GENRE_ID>&force_ch_link_check=(empty)&p={1, 2}` | 2 | paged object (2) |
| `radio/get_genres` | — | 1 | false (1) |
| `radio/get_ordered_list` | `genre=*&fav=0&p={1, 2}` | 2 | paged object (2) |
| `series/get_categories` | — | 6 | false (6) |
| `stb/get_profile` | `hd=1&ver=<VERSION_STRING>&num_banks=2&sn=<SERIAL>&stb_type=MAG520&image_version=<IMAGE_VERSION>&video_out=hdmi&device_id=<DEVICE_ID>&device_id2=<DEVICE_ID2>&signature=<SIGNATURE>&auth_second_step=1&hw_version=<HW_VERSION>&not_valid_token=0&client_type=STB&hw_version_2=<HW_VERSION_2>&timestamp=<TIMESTAMP>&api_signature=<API_SIGNATURE>&metrics=<METRICS_JSON>` | 61 | object (61) |
| `stb/handshake` | `token={(empty), <TOKEN_1>, <TOKEN_2>}` | 62 | object (62) |
| `vod/create_link` | `cmd=<COMMAND>&series=1&forced_storage=(empty)&disable_ad=0&download=0&force_ch_link_check=0` | 2 | object (2) |
| `vod/get_categories` | — | 1 | array of objects (1) |
| `vod/get_genres_by_category_alias` | `cat_alias=<CATEGORY_ALIAS>` | 2 | array of objects (2) |
| `vod/get_ordered_list` | `category=<CATEGORY_ID>&genre={*, <GENRE_ID>}&p=1…91` | 159 | paged object (159) |
| `vod/get_ordered_list` | `category=<CATEGORY_ID>&sortby=added&genre=*&p={1, 2, 3}` | 3 | paged object (3) |
| `vod/get_ordered_list` | `movie_id=<MOVIE_ID>&season_id={0, <SEASON_ID>}&episode_id=0&category=<CATEGORY_ID>&genre=*&fav=0&sortby=added&not_ended=0&hd=0&p=1` | 4 | paged object (4) |
| `vod/get_ordered_list` | `movie_id=<MOVIE_ID>&season_id=<SEASON_ID>&episode_id=<EPISODE_ID>` | 2 | paged object (2) |

## 6. Timing and concurrency

| Action family | Calls | Median header interval | Peak overlapping requests | TCP flows used |
|---|---:|---:|---:|---:|
| All portal | 609 | 242 ms | 12 | 29 |
| VOD list | 168 | 258 ms | 8 | 22 |
| Live link | 58 | 226 ms | 2 | 3 |
| Per-channel EPG | 233 | 224 ms | 6 | 11 |

Concurrency is overlap until the first response header, a lower-bound indicator of simultaneous outstanding work; it is not the configured worker limit or proof of independent portal sessions. Timings include network latency.

## 7. Inferred Media Hub strategies (not observed protocol requirements)

The items below are **inferred implementation strategies** derived from the observations in §§1–6, not protocol mandates proven by the capture:

- **Inferred strategy — bounded category-scoped pagination:** Use category-scoped page fetches and bounded concurrency, prioritizing the visible category; the capture shows up to 8 concurrent VOD list requests across 22 TCP flows. Store page-level cache entries by explicitly requested page `p`, never relying on `cur_page`.
- **Inferred strategy — local search over catalog cache:** The observed first-page scan and single complete category scan do not establish server-side full-catalog search; no server-side text-search parameter appears in the observed requests.
- **Inferred strategy — demand-driven EPG and capability caching:** Cache guide data separately from channel lists; cache `js:false` responses (such as batched range EPG or `series/get_categories`) for the session, and issue per-channel EPG lookups on demand rather than indiscriminately sweeping every channel.
- **Inferred strategy — single-flight session reuse without global request serialization:** Repeated warm handshakes are observed, not a requirement to re-authenticate before every `create_link`. Reuse validated tokens across safe bounded concurrency instead of serializing all portal operations behind one global lock unless portal concurrency limits require it.

For both clients, verify portal-specific behavior on an authorized test account. Avoid logging credentials or raw `cmd`/profile payloads. Respect Media Hub privacy policy independently of the captured clients.
