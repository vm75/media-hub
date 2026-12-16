# GTK desktop reference

Reference only; not a production desktop client or a roadmap milestone. Use the server-served browser for desktop.

The Linux desktop prototype uses GTK 4.8 or later and GStreamer `playbin` with `gtk4paintablesink`.

## Build and run

```
sudo apt install libgtk-4-dev libgstreamer1.0-dev gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
gst-inspect-1.0 gtk4paintablesink
cargo run --locked -p media-hub-desktop
```
Install gtk4paintablesink separately if the distribution does not package it; verify the plugin before launching. Only use authorized portal credentials. Open **Portal settings** to save your portal URL, device credentials, and profile. The portal URL can be a base URL from the Python app, a client page such as `/stalker_portal/c/`, or a full `/server/load.php` URL. **Save** works offline and keeps the settings available when you reopen the app. The app tries to connect at startup using your saved settings. Use **Connect** to retry or apply edits. The app displays connection errors and opens cached categories from the saved account while connecting. It keeps a keyring reference in `portal.json` when a desktop Secret Service and `secret-tool` are available. On other systems it can save to the user-only `portal.json` beside `library.sqlite` in the GLib user data directory. Saving an existing file on a system with a keyring migrates the settings.

Live TV, Movies, and Series open with no category selected. Choose a category to load its titles. **Refresh catalog** reloads the selected category or, when no category is selected, the category names. **Everything** synchronizes visible categories and displays cached titles while synchronization proceeds. Refreshing Everything forces a refresh. Open **Manage categories…** in the current section to hide or show categories for your profile.

To play an episode, select the show and click **Play / Browse series**. Select a season and click Open / Play (or double-click); select an episode and do the same. Use **Back to seasons** to switch seasons. The player saves progress for movies and individual episodes.

To capture input, dropdown, and category save diagnostics, close the running app and start it with `MEDIA_HUB_DESKTOP_DEBUG=1 cargo run --locked -p media-hub-desktop 2>&1 | tee /tmp/media-hub-desktop.log`. The trace records event types, widget types, and category counts.

The section, category, and sort menus open below the toolbar inside the main window. This avoids the [Wayland popup stacking issue in WSLg](https://github.com/microsoft/wslg/issues/1299) while letting GTK choose its normal display backend.

The desktop also supports title filtering, sorting, local favorite and watched toggles, movie details, and playback controls. See the [architecture](ARCHITECTURE.md) for current production clients.

## Reference personalization controls
- Profiles: create, rename, switch and delete an inactive profile (type its exact name to confirm). Profile choice is saved to portal settings; catalog sort is persisted per profile.
- Personal library: recently watched, continue watching, continue series, recently tuned, local favorites and cached portal favorites. Choose a row and Play / Continue. Refresh reloads the selected view. Favorite and watched actions apply to selected titles; add selected items to a named collection.
- Collections: create, rename, delete, add the selected catalog title, remove a member, reorder and play/browse members. Collections are local to the active profile.
- Sync portal favorites and Toggle portal favorite use the account-level Stalker lists for channels, movies, and series. The ordinary Favorite action is local to the current profile.
- In the series browser, select an episode or season to mark/unmark it. Mark through applies across known seasons. Mark series and Unmark series refresh the hierarchy before updating known episodes. Favorite episode and Refresh progress operate on the active series; Continue series refreshes and plays the earliest unwatched episode, resuming it when applicable.
- History is populated after 30 seconds of actual playback or on completion. Short VOD sessions can still resume. The watched threshold is 90% and checkpoints run every 10 seconds.

## Reference playback verification

Run `cargo test --locked --workspace`, then launch the desktop with an authorized portal account and check these cases.

1. Play a seekable movie. Pause and resume, drag the seek control, use both skip buttons and change speed. Check the status for position, duration and available decoder information. Stop and reopen the movie to check resume.
2. Open a stream with multiple audio and subtitle tracks. Check the selected tracks, change audio, enable a subtitle and turn subtitles off. Seek and verify that the manual selection stays active. Save preferred language codes in **Languages** and reopen the stream to verify they apply.
3. Tune from the live TV sidebar, then use **Previous** and **Next** with an excluded category between visible channels. Open **Program guide**, check Now and Next and force a refresh. With a cached guide and an unavailable portal, verify that the guide identifies the cached result.
4. Play an episode. Verify that the sidebar opens its season and selects the episode. Check adjacent episode navigation across seasons and finish an episode with **Auto next episode** enabled. Repeat with the preference disabled and select **Next** manually after playback ends.
5. Enter fullscreen and use Escape to restore the sidebar and catalog controls. Change volume, mute and aspect, switch profiles and return to confirm that playback settings are independent and persist across a restart.
6. Interrupt a running stream. Check for a single automatic reconnect after an eligible stream error, then use **Retry** after a terminal failure. Stop while opening or change profiles while an episode is ending and confirm that the old stream does not start afterward.

## Reference downloads and recording

Series browsing supports **Download episode**, **Download season**, and **Download whole series**. The batch actions fetch the complete requested scope before committing queue entries.

Install FFmpeg and put it on `PATH`. The desktop saves the original video and audio streams in Matroska files in the app's `downloads` data directory. New files use the movie title, the series title followed by `-S01E02`, or the channel name followed by the local recording start time. The portal account shares saved files and the transfer queue across its profiles. Playback progress remains specific to each profile.

- Select a movie and click **Download / Record**. For an episode, open its season and click **Download episode**. Open **Downloads** to follow progress, cancel a download, or retry a failed or canceled one. Queued downloads wait for their portal account to connect. An interrupted download starts again from the beginning.
- Select a live channel and click **Download / Record**. One live recording can run alongside a movie or episode download. In **Downloads**, select the recording and click **Stop and save recording**. Closing the app normally also finalizes an active recording.
- Select a saved file and click **Play saved file**. This works when the portal is unreachable and the saved portal settings are still present. **Remove…** deletes a selected saved file after confirmation.

Run the workspace tests, the loopback fixture test and the GTK offline playback test.

```sh
cargo test --locked --workspace
cargo test --locked -p media-hub-core captures_http_movie_hls_episode_and_live_recording -- --ignored
cargo test --locked -p media-hub-desktop plays_saved_episode_from_downloads_with_portal_disconnected -- --ignored
```

The loopback fixture uses FFmpeg and FFprobe. The GTK test needs a display and GStreamer video plugins. For desktop verification with an authorized portal, queue a movie and an episode, then record and save a live channel while a download runs. Restart while a download is pending and check that the queue continues after reconnecting. With the portal offline, reopen the app and play all three saved files. Seek in the movie or episode, stop, and reopen it to verify resume. Remove a saved file and check that it disappears from the queue and disk.
