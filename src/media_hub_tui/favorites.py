"""Identify catalog titles supported by the portal favourites APIs."""

import re


def favorite_key(item):
    kind = item.get("item_type")
    if kind == "channel":
        key = "itv", item.get("channel_id") or item.get("id")
    elif kind in ("vod", "series"):
        key = "vod", item.get("movie_id") or item.get("video_id") or item.get("id")
    else:
        return None
    return (key[0], str(key[1])) if re.fullmatch(r"[0-9]+", str(key[1])) else None
