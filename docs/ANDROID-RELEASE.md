# Android TV release APK and Google OAuth production

These are independent: sideloading a release APK does not require publishing to Google Play. The Google Cloud OAuth publishing status controls YouTube authorization, not APK distribution.

## 1. Build and sign the APK for sideloading

Install JDK 17, Node 22, FFmpeg, Android SDK platform 36 and build-tools 36.0.0 as in the [Android TV guide](ANDROID-TV.md). Use the existing application ID top.aalay.mediahub. Use the [shared versioning procedure](RELEASE.md) to update versionName and increment versionCode together.

Create a signing key **once** (skip if you already have the release key):

```sh
umask 077
mkdir -p "$HOME/.config/media-hub/signing"
keytool -genkeypair -v -keystore "$HOME/.config/media-hub/signing/media-hub.jks" \
  -alias media-hub -keyalg RSA -keysize 3072 -validity 10000
```

Keep the key and passwords in secure offline backups; never commit them. Losing the key prevents in-place upgrades of sideloaded installations. Set paths, then build and sign:

```sh
export ANDROID_HOME="$HOME/Android/Sdk" # adjust to your SDK
export MEDIA_HUB_ANDROID_KEYSTORE="$HOME/.config/media-hub/signing/media-hub.jks"
export MEDIA_HUB_ANDROID_KEY_ALIAS=media-hub
make apk-release
```

GitHub Actions also builds signed per-ABI release APKs on version tags and attaches them and their checksums to GitHub Releases. Configure the signing secrets in [release setup](RELEASE.md) before pushing a release tag. The signing tool prompts for passwords (for unattended signing, inject MEDIA_HUB_ANDROID_STORE_PASSWORD and MEDIA_HUB_ANDROID_KEY_PASSWORD through a private secret manager; do not put them in Git or the shared server .env). The target compiles the shared UI and split release APKs, aligns, signs, verifies the certificate and writes:
- apps/android-tv/app/build/outputs/apk/release/app-armeabi-v7a-release.apk
- apps/android-tv/app/build/outputs/apk/release/app-armeabi-v7a-release.apk.sha256
- apps/android-tv/app/build/outputs/apk/release/app-arm64-v8a-release.apk
- apps/android-tv/app/build/outputs/apk/release/app-arm64-v8a-release.apk.sha256

Verify the checksums from the output directory, check the target device ABI (`adb -s DEVICE_SERIAL shell getprop ro.product.cpu.abilist`, e.g. `armeabi-v7a` on 32-bit Chromecast with Google TV), and deploy the matching APK:

```sh
cd apps/android-tv/app/build/outputs/apk/release
sha256sum -c app-armeabi-v7a-release.apk.sha256 app-arm64-v8a-release.apk.sha256
adb devices
adb -s DEVICE_SERIAL install -r app-armeabi-v7a-release.apk
```

A debug-signed installation cannot be upgraded by a different release key. Confirm the release certificate, then uninstall the debug package (this clears local app settings and connection credentials) only if necessary, and install the signed APK. Server-side data remains intact. Subsequent releases signed by the same key support in-place updates. Test remote navigation, playback, reconnection and YouTube on the physical device. Do not distribute unsigned or debug APKs as releases.

If Google Play publication is desired later, build a signed AAB and enroll in Play App Signing; the Play Console production track, store listing and applicable testing/review requirements are separate. See [Android signing](https://developer.android.com/studio/publish/app-signing) and [command-line build](https://developer.android.com/build/building-cmdline).

## 2. Move YouTube OAuth from Testing to In production

The server uses the Google OAuth device authorization flow with a TVs and Limited Input devices client, not an Android SHA-fingerprint OAuth client. Keep the OAuth secret and encryption key on the server only.

1. Open [Google Auth Platform — Audience](https://console.cloud.google.com/auth/audience) and select the existing Media Hub Cloud project (not Google Play Console).
2. Check that YouTube Data API v3 is enabled and the OAuth client type is TVs and Limited Input devices. In Data Access, confirm the actual scope is https://www.googleapis.com/auth/youtube.readonly.
3. Review Branding, support email and developer contacts. For a public app, supply valid homepage, privacy policy and verified domain as required.
4. Under Audience, for an External app with status Testing, click **Publish app** and confirm. Check the status becomes In production.
5. Review Verification Center. Publishing is not verification. For personal/limited-audience use, Google documents exceptions; unverified warnings and user caps can still apply. For public distribution of sensitive scopes, follow the verification requirements before onboarding users.
6. Keep the production server's existing client ID, client secret and token encryption key if retaining the same project. Google recommends a separate test project for ongoing development. If switching projects/clients, reconnect each profile; old credentials may not be valid for the new client.
7. After publishing, reconnect Google in Settings → YouTube for each relevant profile as necessary, then verify subscriptions/Watch Next and access after server restart and beyond seven days. Existing test authorizations may need renewed consent; production does not guarantee refresh tokens never expire.

Official references: [Audience and publishing status](https://support.google.com/cloud/answer/15549945), [verification exceptions](https://support.google.com/cloud/answer/13464323/), [sensitive scope verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification), [TV device authorization](https://developers.google.com/identity/protocols/oauth2/limited-input-device).

The operator must perform the Google Console change and real account verification; repository code does not change the Cloud project's publishing status.
