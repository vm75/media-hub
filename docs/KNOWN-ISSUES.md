# Known issues

Media Hub is deployed. This document lists specific unresolved defects and previously observed failures that still need targeted revalidation. Routine regression and operational checks belong in [Development — physical and performance qualification](DEVELOPMENT.md#physical-and-performance-qualification). Missing verification alone is not a confirmed defect.

| Issue | Status / next step |
| --- | --- |
| Live TV codec incompatibility or stalls (historically channels 198 and 265) | Browser-local conversion and Android libVLC fallback are implemented. Verify sustained picture, sound and sync on affected streams; distinguish decoder failure from a stalled provider playlist. |
| Chromecast AMC HD black or obscured picture in inset/fullscreen | Surface clipping changes are implemented; recheck physical rendering and transitions before closing. |
| Artwork or logo missing despite a valid provider URL or an unambiguous fallback match | Placeholders and iptv-org fallback are implemented. Reproduce with affected titles; investigate matching, relay or cache failures. Missing provider artwork by itself is not a defect. |
| Encoded EPG title fragments | Current text normalization trims but does not decode HTML entities. Reproduce and normalize affected provider text. |
| Accidental keyboard activation when entering YouTube on Android TV | Historical observation; recheck on a physical remote before closing. |
| SmartTube handoff succeeds but video remains unwatched | Successful-handoff marking and failed-launch regression coverage exist. Verify the historical failure no longer occurs with the installed SmartTube variant on physical TV. |

The generic navigation, mockup parity, dialog clipping, password login, browser history and placeholder entries have been removed from this defect list. Existing regression tests remain applicable; reopen specific failures if reproduced.

See [historical verification records](https://github.com/vm75/media-hub/tree/bf8db24beba8207ef8f9b3d10d35f1c231100078/docs) for original observations and test evidence.
