---
description: KernelSU के कम जाने-पहचाने फ़ीचर, जैसे /data/adb/ksu/.ksurc से su के लिए कस्टम shell rc फ़ाइल लोड करना।
---

# छिपे हुए फ़ीचर {#hidden-features}

## .ksurc {#ksurc}

डिफ़ॉल्ट रूप से, `/system/bin/sh` `/system/etc/mkshrc` को लोड करता है।

आप `/data/adb/ksu/.ksurc` फ़ाइल बनाकर su से अपनी कस्टम rc फ़ाइल लोड करवा सकते हैं।
