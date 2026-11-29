---
description: One-shot script मॉड्यूल जैसी ZIP फ़ाइलें होती हैं, जिन्हें KernelSU मैनेजर इंस्टॉल करने की जगह root shell में एक बार चलाता है। इसमें पैकेज लेआउट, params.json और पब्लिश करने की जानकारी शामिल है।
---

# One-shot script {#one-shot-scripts}

One-shot script एक ऐसी ZIP है जिसे KernelSU मैनेजर इंस्टॉल करने की जगह **एक बार चलाता है**। इसे मॉड्यूल की तरह ही पैकेज किया जाता है, लेकिन डिवाइस पर कुछ भी बाकी नहीं रहता: मैनेजर ZIP को एक प्राइवेट डायरेक्टरी में एक्सट्रैक्ट करता है, उसमें घोषित पैरामीटर पूछता है, `action.sh` का सोर्स दिखाता है और उसे root shell में चलाता है। इसका इस्तेमाल किसी छिपी हुई सेटिंग को अनलॉक करने या लॉग एक्सपोर्ट करने जैसे कामों के लिए करें; जिस चीज़ को बूट पर चलना ज़रूरी हो या जो सिस्टम पार्टिशन में बदलाव करे, उसे [मॉड्यूल](module.md) होना चाहिए।

## पैकेज लेआउट {#package-layout}

```txt
<id>-<version>.zip
├── module.prop      # module.prop के सामान्य फ़ील्ड + oneshot=true
├── action.sh        # ज़रूरी: वह स्क्रिप्ट जिसे मैनेजर चलाता है
├── params.json      # वैकल्पिक: चलाने से पहले पूछे जाने वाले पैरामीटर
├── customize.sh     # वैकल्पिक: सिर्फ़ तब इस्तेमाल होती है जब ZIP को मॉड्यूल के रूप में इंस्टॉल किया जाए
└── other files      # वह डेटा जिसे स्क्रिप्ट $MODPATH के ज़रिए पढ़ती है
```

`module.prop` में वही फ़ील्ड होते हैं जो किसी [मॉड्यूल](module.md#module-prop) में होते हैं, और साथ में `oneshot` जुड़ जाता है:

```txt
id=example_script
name=Example Script
version=v1
versionCode=1
author=Alice
description=Does a thing once
oneshot=true
```

`oneshot` को `metamodule` की तरह ही पढ़ा जाता है: आगे-पीछे के whitespace को छोड़कर, वैल्यू `1` या `true` होनी चाहिए (case-insensitive)। इसके अलावा कुछ भी होने पर, या `oneshot` लाइन न होने पर, इसे सामान्य मॉड्यूल माना जाता है।

सिर्फ़ मॉड्यूल के काम आने वाली फ़ाइलें, जैसे `post-fs-data.sh`, `service.sh`, `system.prop`, `sepolicy.rule` या `system/` डायरेक्टरी, इसमें शामिल न करें: one-shot रन में इनका कभी इस्तेमाल नहीं होता। One-shot script कोई metamodule नहीं हो सकती।

## स्क्रिप्ट चलाना {#running-a-script}

One-shot script चलाने के दो तरीके हैं:

- **मॉड्यूल स्टोर से**: [KernelSU Modules](https://modules.kernelsu.org) रजिस्ट्री की जिन एंट्री में `kind: script` होता है, उन पर "Script" बैज दिखता है और **Install** की जगह **Run** बटन होता है। डाउनलोड की गई फ़ाइल को रजिस्ट्री में दर्ज साइज़ और SHA-256 से मिलाया जाता है, और `module.prop` में रजिस्टर की गई `id` होनी ज़रूरी है।
- **लोकल ZIP से**: अगर आप स्टोरेज से कोई एक ZIP चुनते हैं (या किसी दूसरे ऐप से खोलते हैं) और उसकी `module.prop` में `oneshot=true` है, तो इंस्टॉलर की जगह रन पेज खुलता है। इस पेज पर **Install as module anyway** का विकल्प भी मिलता है।

चलाने से पहले, मैनेजर जाँचता है कि `module.prop` में `oneshot` एक वैध `id` के साथ घोषित है और ZIP के root में `action.sh` मौजूद है; इसके बाद वह ZIP को एक्सट्रैक्ट करता है। Absolute पाथ, `..`, symlink और स्पेशल फ़ाइलें अस्वीकार कर दी जाती हैं, और एक्सट्रैक्ट किए गए कंटेंट की सीमा 64 MiB और 4096 एंट्री है।

रन पेज पर पैरामीटर फ़ॉर्म, `action.sh` का सोर्स और इस डिवाइस पर पिछला रन दिखता है। पुष्टि के बाद, मैनेजर स्क्रिप्ट को global mount namespace में एक नए root shell में चलाता है, ठीक मॉड्यूल के Action बटन की तरह:

```sh
cd <dir> && <env> /data/adb/ksu/bin/busybox sh ./action.sh </dev/null
```

आउटपुट, Action के आउटपुट की तरह ही दिखाया जाता है और उसे सेव किया जा सकता है। इसके बाद एक्सट्रैक्ट की गई डायरेक्टरी हटा दी जाती है। मैनेजर सिर्फ़ पिछला रन (वर्शन और exit code) याद रखता है; इंस्टॉल होने जैसी कोई स्थिति नहीं होती और अपडेट की जाँच भी नहीं होती।

### एनवायरनमेंट वेरिएबल {#environment-variables}

| वेरिएबल | वैल्यू |
| --- | --- |
| `ASH_STANDALONE` | `1` |
| `KSU` | `true` |
| `KSU_VER`, `KSU_VER_CODE`, `KSU_KERNEL_VER_CODE` | KernelSU के वर्शन, मॉड्यूल की तरह ही |
| `KSU_LATE_LOAD` | `1`, सिर्फ़ [late-load mode](module.md#late-load-mode) में |
| `KSU_MODULE` | स्क्रिप्ट की ID |
| `KSU_ONESHOT` | `1`, ताकि one-shot रन को इंस्टॉल किए गए मॉड्यूल के Action बटन से अलग पहचाना जा सके |
| `MODPATH` | एक्सट्रैक्शन डायरेक्टरी; अपनी डेटा फ़ाइलें यहीं से पढ़ें |
| `PATH` | `$PATH:/data/adb/ksu/bin` |
| `KSU_PARAM_<KEY>` | हर पैरामीटर के लिए एक, देखें [`params.json`](#params-json) |

Stdin `/dev/null` होता है, इसलिए स्क्रिप्ट इंटरैक्टिव तरीके से इनपुट नहीं पढ़ सकती; इसकी जगह पैरामीटर घोषित करें।

### Exit code {#exit-codes}

| Exit code | मतलब |
| --- | --- |
| `0` | सफल। |
| `2` | इस डिवाइस पर लागू नहीं; इसे विफलता के रूप में नहीं, बल्कि एक सूचना के रूप में दिखाया जाता है। |
| इसके अलावा कुछ भी | विफल। |

## `params.json` {#params-json}

`params.json` वैकल्पिक है। यह ZIP के root में होती है, UTF-8 JSON होती है और इसका साइज़ ज़्यादा से ज़्यादा 64 KiB हो सकता है। मैनेजर इससे एक फ़ॉर्म बनाता है और हर वैल्यू को `KSU_PARAM_<KEY>` के रूप में `action.sh` को पास करता है।

```json
{
  "schemaVersion": 1,
  "params": [
    {
      "key": "ENABLE_FASTBOOT",
      "type": "bool",
      "label": "Also enable fastboot",
      "description": "Optional longer help text",
      "default": true
    },
    { "key": "MODE", "type": "enum", "label": "Mode", "default": "a",
      "options": [ { "value": "a", "label": "A" }, { "value": "b" } ] },
    { "key": "NAME", "type": "string", "label": "Name", "default": "", "maxLength": 64,
      "required": false },
    { "key": "COUNT", "type": "int", "label": "Count", "default": 1, "min": 0, "max": 10 }
  ]
}
```

| फ़ील्ड | नियम |
| --- | --- |
| `schemaVersion` | `1` होना ज़रूरी है। |
| `params` | अधिकतम 16 पैरामीटर। |
| `key` | `^[A-Z][A-Z0-9_]{0,31}$`, यूनीक। वैल्यू स्क्रिप्ट तक `KSU_PARAM_<key>` के रूप में पहुँचती है। |
| `type` | `bool`, `enum`, `string` या `int`। |
| `label` | ज़रूरी, 1–200 कैरेक्टर। Label जैसे लिखे गए हैं वैसे ही दिखाए जाते हैं (सिर्फ़ एक भाषा में)। |
| `description` | वैकल्पिक, `label` वाले ही नियम। |

हर type के हिसाब से:

| Type | फ़ील्ड | किस रूप में पास होता है |
| --- | --- | --- |
| `bool` | `default`: `true` / `false` (डिफ़ॉल्ट `false`)। | `true` / `false` |
| `enum` | `options`: 1–32 एंट्री `{value, label?}`; `value` को `^[A-Za-z0-9._-]{1,64}$` से मैच करना चाहिए और यूनीक होना चाहिए। `default` इन्हीं वैल्यू में से कोई एक होना चाहिए (डिफ़ॉल्ट: पहला विकल्प)। | विकल्प की वैल्यू |
| `string` | `default` (डिफ़ॉल्ट `""`), `maxLength` 1–1024 (डिफ़ॉल्ट 256), `required` (डिफ़ॉल्ट `false`; required न होने पर खाली वैल्यू की इजाज़त है)। वैल्यू में NUL या लाइन ब्रेक नहीं हो सकते। | जैसा डाला गया |
| `int` | वैकल्पिक `min` / `max` और `default` (डिफ़ॉल्ट `min`, या `min` न होने पर `0`); 32-bit signed integer। | दशमलव (decimal) संख्या |

हर पैरामीटर का `default` उसकी अपनी शर्तों पर खरा उतरना चाहिए। अगर `params.json` अमान्य है, तो मैनेजर स्क्रिप्ट चलाने से मना कर देता है।

::: warning
`string` वैल्यू के फ़ॉर्मैट की कोई जाँच नहीं होती। हर वैल्यू single quote में पास की जाती है, इसलिए `action.sh` शुरू करने वाला shell उसे कभी expand नहीं करता, लेकिन फिर भी `action.sh` को उसे validate करना चाहिए और इस्तेमाल करते समय quote करना चाहिए।
:::

## उदाहरण {#example}

```sh
#!/system/bin/sh
# action.sh
MODPATH=${MODPATH:-${0%/*}}

if [ "$(getprop ro.miui.ui.version.name)" = "" ]; then
  echo "Not a MIUI device"
  exit 2
fi

echo "Mode: ${KSU_PARAM_MODE:-a}"
if [ "$KSU_PARAM_ENABLE_FASTBOOT" = "true" ]; then
  sh "$MODPATH/fastboot.sh" || exit 1
fi
echo "Done"
```

## पुराने मैनेजर के साथ कम्पैटिबिलिटी {#compatibility-with-older-managers}

जिन मैनेजर में one-shot का सपोर्ट नहीं है, वे ZIP को सामान्य मॉड्यूल की तरह इंस्टॉल कर देते हैं, जिसका Action बटन `action.sh` चलाता है। ध्यान रखें कि `action.sh` उस स्थिति में भी काम करे: वहाँ `KSU_ONESHOT`, `MODPATH` और `KSU_PARAM_*` सेट नहीं होते और working डायरेक्टरी मॉड्यूल की डायरेक्टरी होती है। ऊपर के उदाहरण की तरह डिफ़ॉल्ट वैल्यू पर fallback करें:

```sh
MODPATH=${MODPATH:-${0%/*}}
MODE=${KSU_PARAM_MODE:-a}
```

## पब्लिश करना {#publishing}

One-shot script को [KernelSU Modules](https://modules.kernelsu.org) पर पब्लिश करने के लिए `module.yaml` में `kind: script` सेट करें। रजिस्ट्री के नियमों के लिए [Script entries](https://github.com/KernelSU-Modules/tools/blob/main/docs/developers/module-yaml.md#script-entries-kind-script) देखें।
