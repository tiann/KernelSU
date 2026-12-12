---
description: KernelSU मॉड्यूल डेवलप करने की गाइड, जिसमें मॉड्यूल का लेआउट, module.prop, customize.sh इंस्टॉलर, boot स्क्रिप्ट और late-load mode शामिल हैं।
---

# मॉड्यूल गाइड {#module-guide}

KernelSU एक मॉड्यूल मैकेनिज़्म देता है, जिससे system पार्टीशन की integrity बनाए रखते हुए system डायरेक्टरी में बदलाव जैसा असर हासिल किया जा सकता है। इस मैकेनिज़्म को आम तौर पर "systemless" कहा जाता है।

KernelSU का मॉड्यूल मैकेनिज़्म लगभग Magisk जैसा ही है। अगर आप Magisk मॉड्यूल डेवलपमेंट से परिचित हैं, तो KernelSU मॉड्यूल डेवलप करना काफ़ी मिलता-जुलता है। आप नीचे दिया गया मॉड्यूल का परिचय छोड़कर सीधे [Magisk से अंतर](difference-with-magisk.md) पढ़ सकते हैं।

::: warning METAMODULE सिर्फ़ सिस्टम फ़ाइलों में बदलाव के लिए ज़रूरी है
KernelSU `system` डायरेक्टरी को माउंट करने के लिए [metamodule](metamodule.md) आर्किटेक्चर इस्तेमाल करता है। **सिर्फ़ तब, जब आपके मॉड्यूल को `/system` की फ़ाइलों में बदलाव करना हो** (`system` डायरेक्टरी के ज़रिए), आपको कोई metamodule (जैसे [meta-overlayfs](https://github.com/tiann/KernelSU/releases)) इंस्टॉल करना होगा। मॉड्यूल के बाक़ी फ़ीचर, जैसे स्क्रिप्ट, sepolicy नियम और system.prop, metamodule के बिना भी काम करते हैं।
:::

## WebUI {#webui}

KernelSU के मॉड्यूल इंटरफ़ेस दिखाने और यूज़र के साथ इंटरैक्ट करने की सुविधा सपोर्ट करते हैं। ज़्यादा जानकारी के लिए [WebUI दस्तावेज़](module-webui.md) देखें।

## मॉड्यूल कॉन्फ़िगरेशन {#module-configuration}

KernelSU में एक बिल्ट-इन कॉन्फ़िगरेशन सिस्टम है, जिससे मॉड्यूल स्थायी या अस्थायी key-value सेटिंग्स स्टोर कर सकते हैं। ज़्यादा जानकारी के लिए [मॉड्यूल कॉन्फ़िगरेशन दस्तावेज़](module-config.md) देखें।

## One-shot script {#one-shot-scripts}

मॉड्यूल ZIP एक one-shot script भी हो सकती है, जिसे KernelSU मैनेजर इंस्टॉल करने के बजाय सिर्फ़ एक बार चलाता है। ज़्यादा जानकारी के लिए [One-shot script दस्तावेज़](module-script.md) देखें।

## BusyBox {#busybox}

KernelSU के साथ एक फ़ीचर-कम्प्लीट BusyBox binary आती है (पूरे SELinux सपोर्ट के साथ)। यह executable `/data/adb/ksu/bin/busybox` पर मौजूद है। KernelSU का BusyBox रनटाइम पर चालू/बंद किया जा सकने वाला "ASH Standalone Shell Mode" सपोर्ट करता है। Standalone Mode का मतलब यह है कि BusyBox के `ash` shell में चलते समय हर कमांड सीधे BusyBox के अंदर का applet इस्तेमाल करेगी, चाहे `PATH` में कुछ भी सेट हो। उदाहरण के लिए, `ls`, `rm`, `chmod` जैसी कमांड `PATH` में मौजूद चीज़ों को इस्तेमाल **नहीं** करेंगी (Android में डिफ़ॉल्ट रूप से ये क्रमशः `/system/bin/ls`, `/system/bin/rm` और `/system/bin/chmod` होंगी), बल्कि सीधे BusyBox के internal applets को कॉल करेंगी। इससे यह पक्का होता है कि स्क्रिप्ट हमेशा एक अनुमानित (predictable) environment में चलें और उनके पास हमेशा कमांड का पूरा सेट हो, चाहे वे किसी भी Android वर्शन पर चल रही हों। किसी कमांड को BusyBox इस्तेमाल _न_ करने के लिए मजबूर करना हो, तो आपको executable को पूरे path के साथ कॉल करना होगा।

KernelSU के context में चलने वाली हर shell स्क्रिप्ट BusyBox के `ash` shell में Standalone Mode चालू रखकर चलाई जाती है। Third-party डेवलपर्स के लिए जो बात मायने रखती है, वह यह है कि इसमें सभी boot स्क्रिप्ट और मॉड्यूल इंस्टॉलेशन स्क्रिप्ट शामिल हैं।

जो लोग Standalone Mode फ़ीचर को KernelSU के बाहर इस्तेमाल करना चाहते हैं, उनके लिए इसे चालू करने के 2 तरीक़े हैं:

1. Environment variable `ASH_STANDALONE` को `1` पर सेट करें <br>उदाहरण: `ASH_STANDALONE=1 /data/adb/ksu/bin/busybox sh <script>`
2. कमांड-लाइन विकल्पों से चालू करें:<br>`/data/adb/ksu/bin/busybox sh -o standalone <script>`

यह पक्का करने के लिए कि बाद में चलने वाले सभी `sh` shell भी Standalone Mode में चलें, विकल्प 1 बेहतर तरीक़ा है (और KernelSU तथा KernelSU मैनेजर अंदरूनी तौर पर यही इस्तेमाल करते हैं), क्योंकि environment variables child processes को inherit होते हैं।

::: tip MAGISK से अंतर
KernelSU का BusyBox अब सीधे Magisk प्रोजेक्ट से compile की गई binary फ़ाइल इस्तेमाल कर रहा है। **Magisk का शुक्रिया!** इसलिए आपको Magisk और KernelSU में BusyBox स्क्रिप्ट की compatibility समस्याओं की चिंता करने की ज़रूरत नहीं है, क्योंकि दोनों बिलकुल एक जैसे हैं!
:::

## KernelSU मॉड्यूल {#kernelsu-modules}

KernelSU मॉड्यूल `/data/adb/modules` में रखा गया एक फ़ोल्डर होता है, जिसकी संरचना नीचे दी गई है:

```txt
/data/adb/modules
├── .
├── .
|
├── $MODID                  <--- फ़ोल्डर का नाम मॉड्यूल की ID पर रखा जाता है
│   │
│   │      *** मॉड्यूल की पहचान ***
│   │
│   ├── module.prop         <--- इस फ़ाइल में मॉड्यूल का metadata रहता है
│   │
│   │      *** मुख्य सामग्री ***
│   │
│   ├── system              <--- अगर skip_mount मौजूद नहीं है, तो यह फ़ोल्डर माउंट किया जाएगा
│   │   ├── ...
│   │   ├── ...
│   │   └── ...
│   │
│   │      *** स्टेटस फ़्लैग ***
│   │
│   ├── skip_mount          <--- अगर मौजूद है, तो KernelSU आपका system फ़ोल्डर माउंट नहीं करेगा
│   ├── disable             <--- अगर मौजूद है, तो मॉड्यूल disable रहेगा
│   ├── remove              <--- अगर मौजूद है, तो अगले रीबूट पर मॉड्यूल हटा दिया जाएगा
│   │
│   │      *** वैकल्पिक फ़ाइलें ***
│   │
│   ├── post-fs-data.sh     <--- यह स्क्रिप्ट post-fs-data में चलाई जाएगी
│   ├── post-mount.sh       <--- यह स्क्रिप्ट post-mount में चलाई जाएगी
│   ├── service.sh          <--- यह स्क्रिप्ट late_start service में चलाई जाएगी
│   ├── boot-completed.sh   <--- यह स्क्रिप्ट बूट पूरा होने पर चलाई जाएगी
|   ├── uninstall.sh        <--- यह स्क्रिप्ट तब चलाई जाएगी जब KernelSU आपका मॉड्यूल हटाएगा
|   ├── action.sh           <--- यह स्क्रिप्ट तब चलाई जाएगी जब यूज़र KernelSU ऐप में Action बटन दबाएगा
│   ├── system.prop         <--- इस फ़ाइल की properties को resetprop द्वारा system properties के रूप में लोड किया जाएगा
│   ├── sepolicy.rule       <--- अतिरिक्त कस्टम sepolicy नियम
│   ├── initrc/             <--- इस डायरेक्टरी की .rc फ़ाइलें बूट पर init.rc में inject की जाएँगी
│   │   ├── myservice.rc
│   │   └── ...
│   ├── preinit/            <--- preinit.conf और उसकी फ़ाइलें, SELinux policy लोड होने से पहले चलती हैं
│   │
│   │      *** अपने-आप जनरेट होती हैं, इन्हें मैन्युअली न बनाएँ और न बदलें ***
│   │
│   ├── vendor              <--- $MODID/system/vendor का symlink
│   ├── product             <--- $MODID/system/product का symlink
│   ├── system_ext          <--- $MODID/system/system_ext का symlink
│   │
│   │      *** कोई भी अतिरिक्त फ़ाइल / फ़ोल्डर रखे जा सकते हैं ***
│   │
│   ├── ...
│   └── ...
|
├── another_module
│   ├── .
│   └── .
├── .
├── .
```

::: tip MAGISK से अंतर
KernelSU में Zygisk का बिल्ट-इन सपोर्ट नहीं है, इसलिए मॉड्यूल में Zygisk से जुड़ी कोई सामग्री नहीं होती। फिर भी, Zygisk मॉड्यूल सपोर्ट करने के लिए आप [ZygiskNext](https://github.com/Dr-TSNG/ZygiskNext) इस्तेमाल कर सकते हैं। ऐसे में Zygisk मॉड्यूल की सामग्री ठीक वैसी ही होती है जैसी Magisk में सपोर्टेड है।
:::

### module.prop {#module-prop}

`module.prop` मॉड्यूल की कॉन्फ़िगरेशन फ़ाइल है। KernelSU में, अगर किसी मॉड्यूल में यह फ़ाइल नहीं है, तो उसे मॉड्यूल के रूप में नहीं पहचाना जाएगा। इस फ़ाइल का फ़ॉर्मैट इस तरह है:

```txt
id=<string>
name=<string>
version=<string>
versionCode=<int>
author=<string>
description=<string>
updateJson=<url> (optional)
actionIcon=<path> (optional)
webuiIcon=<path> (optional)
```

- `id` को इस regular expression से मेल खाना चाहिए: `^[a-zA-Z][a-zA-Z0-9._-]+$`<br>
  उदाहरण: ✓ `a_module`, ✓ `a.module`, ✓ `module-101`, ✗ `a module`, ✗ `1_module`, ✗ `-a-module`<br>
  यह आपके मॉड्यूल का **unique identifier** है। एक बार पब्लिश करने के बाद इसे नहीं बदलना चाहिए।
- `versionCode` एक **integer** होना चाहिए। इसका इस्तेमाल वर्शन की तुलना करने के लिए होता है।
- ऊपर जिनका ज़िक्र नहीं हुआ, वे बाक़ी फ़ील्ड कोई भी **एक लाइन** की string हो सकते हैं।
- ध्यान रखें कि line break का टाइप `UNIX (LF)` हो, न कि `Windows (CR+LF)` या `Macintosh (CR)`।
- `actionIcon` और `webuiIcon` वैकल्पिक icon path हैं, जो मैनेजर में मॉड्यूल के
  action शॉर्टकट और WebUI शॉर्टकट के डिफ़ॉल्ट icon के रूप में इस्तेमाल होते हैं। ये
  path मॉड्यूल की root डायरेक्टरी के relative होने चाहिए। उदाहरण के लिए,
  `actionIcon=icon/icon.png` को `<MODDIR>/icon/icon.png` के रूप में resolve किया जाएगा।

::: tip डायनामिक DESCRIPTION
`description` फ़ील्ड को मॉड्यूल कॉन्फ़िगरेशन सिस्टम की मदद से रनटाइम पर डायनामिक रूप से override किया जा सकता है। विवरण के लिए [मॉड्यूल का description ओवरराइड करना](module-config.md#overriding-module-description) देखें।
:::

### Shell स्क्रिप्ट {#shell-scripts}

`post-fs-data.sh` और `service.sh` का अंतर समझने के लिए कृपया [Boot स्क्रिप्ट](#boot-scripts) सेक्शन पढ़ें। ज़्यादातर मॉड्यूल डेवलपर्स के लिए, अगर सिर्फ़ एक boot स्क्रिप्ट चलानी है तो `service.sh` काफ़ी होनी चाहिए; अगर आपको स्क्रिप्ट बूट पूरा होने के बाद चलानी है, तो `boot-completed.sh` इस्तेमाल करें। अगर आप OverlayFS माउंट होने के बाद कुछ करना चाहते हैं, तो `post-mount.sh` इस्तेमाल करें।

अपने मॉड्यूल की सभी स्क्रिप्ट में, मॉड्यूल की base डायरेक्टरी का path पाने के लिए `MODDIR=${0%/*}` इस्तेमाल करें; स्क्रिप्ट में अपने मॉड्यूल का path hardcode **न** करें।

::: tip MAGISK से अंतर
कोई स्क्रिप्ट KernelSU में चल रही है या Magisk में, यह पता करने के लिए आप environment variable `KSU` इस्तेमाल कर सकते हैं। KernelSU में चलने पर इसकी वैल्यू `true` सेट होगी।
:::

### `system` डायरेक्टरी {#system-directory}

सिस्टम के बूट होने के बाद इस डायरेक्टरी की सामग्री सिस्टम के `/system` पार्टीशन के ऊपर overlay की जाएगी। इसका मतलब है कि:

::: tip METAMODULE की ज़रूरत
`system` डायरेक्टरी तभी माउंट होती है जब आपने माउंटिंग की सुविधा देने वाला कोई metamodule (जैसे `meta-overlayfs`) इंस्टॉल किया हो। मॉड्यूल कैसे माउंट होंगे, यह metamodule ही संभालता है। ज़्यादा जानकारी के लिए [Metamodule गाइड](metamodule.md) देखें।
:::

1. सिस्टम की संबंधित डायरेक्टरी में मौजूद फ़ाइलों जैसे ही नाम वाली फ़ाइलें इस डायरेक्टरी की फ़ाइलों से overwrite हो जाएँगी।
2. सिस्टम की संबंधित डायरेक्टरी में मौजूद फ़ोल्डरों जैसे ही नाम वाले फ़ोल्डर इस डायरेक्टरी के फ़ोल्डरों के साथ merge हो जाएँगे।

अगर आप मूल system डायरेक्टरी की कोई फ़ाइल या फ़ोल्डर डिलीट करना चाहते हैं, तो आपको मॉड्यूल डायरेक्टरी में `mknod filename c 0 0` से उसी फ़ाइल/फ़ोल्डर के नाम की एक फ़ाइल बनानी होगी। इस तरह OverlayFS सिस्टम इस फ़ाइल को अपने-आप "whiteout" कर देगा, मानो उसे डिलीट कर दिया गया हो (/system पार्टीशन असल में नहीं बदलता)।

हटाने का काम करने के लिए आप `customize.sh` में `REMOVE` नाम का एक variable भी declare कर सकते हैं, जिसमें डायरेक्टरी की सूची हो; KernelSU मॉड्यूल की संबंधित डायरेक्टरी में अपने-आप `mknod <TARGET> c 0 0` चला देगा। उदाहरण के लिए:

```sh
REMOVE="
/system/app/YouTube
/system/app/Bloatware
"
```

ऊपर की सूची `mknod $MODPATH/system/app/YouTube c 0 0` और `mknod $MODPATH/system/app/Bloatware c 0 0` चलाएगी; मॉड्यूल के लागू होने के बाद `/system/app/YouTube` और `/system/app/Bloatware` हट जाएँगे।

अगर आप सिस्टम की किसी डायरेक्टरी को replace करना चाहते हैं, तो आपको अपनी मॉड्यूल डायरेक्टरी में उसी path वाली एक डायरेक्टरी बनानी होगी, और फिर उस डायरेक्टरी पर `setfattr -n trusted.overlay.opaque -v y <TARGET>` से attribute सेट करना होगा। इस तरह OverlayFS सिस्टम अपने-आप सिस्टम की संबंधित डायरेक्टरी को replace कर देगा (/system पार्टीशन को बदले बिना)।

आप अपनी `customize.sh` फ़ाइल में `REPLACE` नाम का एक variable declare कर सकते हैं, जिसमें replace की जाने वाली डायरेक्टरी की सूची हो; KernelSU आपकी मॉड्यूल डायरेक्टरी में ज़रूरी ऑपरेशन अपने-आप कर देगा। उदाहरण के लिए:

```sh
REPLACE="
/system/app/YouTube
/system/app/Bloatware
"
```

यह सूची अपने-आप `$MODPATH/system/app/YouTube` और `$MODPATH/system/app/Bloatware` डायरेक्टरी बनाएगी, और फिर `setfattr -n trusted.overlay.opaque -v y $MODPATH/system/app/YouTube` और `setfattr -n trusted.overlay.opaque -v y $MODPATH/system/app/Bloatware` चलाएगी। मॉड्यूल के लागू होने के बाद `/system/app/YouTube` और `/system/app/Bloatware` ख़ाली डायरेक्टरी से replace हो जाएँगी।

::: tip MAGISK से अंतर
KernelSU एक [metamodule आर्किटेक्चर](metamodule.md) इस्तेमाल करता है, जिसमें माउंटिंग का काम प्लग करने योग्य metamodule को सौंपा जाता है। आधिकारिक `meta-overlayfs` metamodule systemless बदलावों के लिए kernel का OverlayFS इस्तेमाल करता है, जबकि Magisk अपने कोर में ही बना हुआ magic mount (bind mount) इस्तेमाल करता है। दोनों का मक़सद एक ही है: `/system` पार्टीशन को भौतिक रूप से बदले बिना `/system` की फ़ाइलों में बदलाव करना। KernelSU का तरीक़ा ज़्यादा flexibility देता है और detection surface को कम करता है।
:::

अगर आपकी OverlayFS में दिलचस्पी है, तो Linux Kernel का [OverlayFS पर दस्तावेज़](https://docs.kernel.org/filesystems/overlayfs.html) पढ़ने की सलाह दी जाती है। KernelSU के metamodule सिस्टम के विवरण के लिए [Metamodule गाइड](metamodule.md) देखें।

### system.prop {#system-prop}

यह फ़ाइल `build.prop` जैसा ही फ़ॉर्मैट अपनाती है। हर लाइन `[key]=[value]` के रूप में होती है।

### sepolicy.rule {#sepolicy-rule}

अगर आपके मॉड्यूल को कुछ अतिरिक्त sepolicy पैच चाहिए, तो वे नियम इस फ़ाइल में जोड़ें। इस फ़ाइल की हर लाइन को एक policy statement माना जाएगा।

### initrc Injection {#initrc-injection}

KernelSU, सिस्टम के `init.rc` में कस्टम Android Init RC directives inject करने का एक मैकेनिज़्म देता है। इससे मॉड्यूल system पार्टीशन को बदले बिना कस्टम Android services रजिस्टर कर सकते हैं, property triggers सेट कर सकते हैं, या Init language के दूसरे actions कर सकते हैं।

बूट के दौरान KernelSU का kernel मॉड्यूल `read()` और `fstat()` system calls को इंटरसेप्ट करता है। जब Android का init प्रोसेस `/system/etc/init/hw/init.rc` पढ़ता है, तो KernelSU पारदर्शी तरीक़े से कस्टम RC सामग्री को फ़ाइल के अंत में जोड़ देता है। init प्रोसेस इन inject की गई directives को ठीक वैसे ही parse करता है जैसे init.rc की मूल सामग्री को।

Userspace की तरफ़, ksud सभी enabled मॉड्यूल की `.rc` फ़ाइलों को जोड़कर एक ही `modules.rc` फ़ाइल बनाता है, जो `/metadata` पार्टीशन पर स्टोर होती है। जब भी किसी मॉड्यूल की स्थिति बदलती है (install, enable, disable, uninstall आदि), यह फ़ाइल अपने-आप दोबारा जनरेट हो जाती है।

#### मॉड्यूल की initrc फ़ाइलें {#module-initrc-files}

अपनी मॉड्यूल डायरेक्टरी में `initrc/` नाम की subdirectory बनाएँ और अपनी `.rc` फ़ाइलें वहाँ रखें:

```txt
/data/adb/modules/<MODID>/
├── initrc/
│   ├── myservice.rc
│   └── another.rc
└── ...
```

::: tip
- फ़ाइलों का extension `.rc` होना चाहिए।
- जब तक मॉड्यूल enabled है, `initrc/` डायरेक्टरी की सभी `.rc` फ़ाइलें शामिल की जाएँगी (executable permission ज़रूरी नहीं है)।
- डायरेक्टरी के अंदर फ़ाइलें **फ़ाइल के नाम के वर्णानुक्रम (alphabetical order)** में प्रोसेस होती हैं, और मॉड्यूल **मॉड्यूल ID के वर्णानुक्रम** में प्रोसेस होते हैं।
:::

#### General initrc फ़ाइलें {#general-initrc-files}

मॉड्यूल-स्तर की RC फ़ाइलों के अलावा, आप `.rc` फ़ाइलें global डायरेक्टरी में भी रख सकते हैं:

```txt
/data/adb/initrc.d/
├── myservice.rc
└── another.rc
```

::: warning General initrc फ़ाइलों के लिए executable permission ज़रूरी है
मॉड्यूल की `initrc/` डायरेक्टरी के उलट, `/data/adb/initrc.d/` की फ़ाइलों के पास शामिल होने के लिए **executable permission होनी ही चाहिए**। जिन `.rc` फ़ाइलों के पास executable permission नहीं है, उन्हें बिना कोई सूचना दिए छोड़ दिया जाएगा।
:::

General `initrc.d/` फ़ाइलें किसी भी मॉड्यूल की RC फ़ाइलों से पहले प्रोसेस होती हैं।

#### उदाहरण {#example}

यहाँ एक उदाहरण `.rc` फ़ाइल है जो एक कस्टम Android service रजिस्टर करती है:

```rc
service myservice /data/adb/modules/mymodule/bin/myservice
    user root
    group root
    disabled
    seclabel u:r:ksu:s0

on property:sys.boot_completed=1
    start myservice
```

अगर यह फ़ाइल `/data/adb/modules/mymodule/initrc/myservice.rc` पर रखी जाती है, तो यह बूट पर `myservice` नाम की service रजिस्टर करेगी और `sys.boot_completed=1` होने पर उसे शुरू कर देगी।

#### मैन्युअल रिफ़्रेश {#manual-refresh}

आप नीचे दी गई कमांड से `modules.rc` को मैन्युअली दोबारा जनरेट करवा सकते हैं (बदलाव अगले बूट पर लागू होंगे):

```sh
ksud initrc refresh
```

::: tip
- initrc injection बूट प्रक्रिया में बहुत ही शुरुआती चरण में होता है (जब init, init.rc पढ़ता है), यानी post-fs-data और किसी भी मॉड्यूल स्क्रिप्ट के चलने से **पहले**।
- Inject की गई RC सामग्री को init मूल init.rc का ही हिस्सा मानता है, और इसमें Android Init language का पूरा syntax सपोर्ट होता है (service definitions, triggers, property settings आदि)।
- initrc injection **late-load mode** में **उपलब्ध नहीं है**, क्योंकि उस mode में system call hooks इंस्टॉल नहीं होते।
- ksud से image पैच करते समय `--no-custom-rc` पैरामीटर देकर मॉड्यूल RC injection को बंद किया जा सकता है।
:::

### preinit {#preinit}

मॉड्यूल **SELinux policy लोड होने से पहले और init.rc के parse होने से पहले** कुछ actions चला सकता है, जैसे कोई kernel module लोड करना, कोई static प्रोग्राम चलाना या procfs/sysfs में लिखना। इन्हें `preinit/` डायरेक्टरी में रखें, जिसका विवरण `preinit/preinit.conf` में दिया जाता है:

```txt
/data/adb/modules/<MODID>/
├── preinit/
│   ├── preinit.conf
│   ├── kmod/foo.ko
│   └── bin/fixup
└── ...
```

ksud हर enabled मॉड्यूल की पूरी `preinit/` डायरेक्टरी को `/metadata` पार्टीशन में कॉपी करता है। अगले बूट पर, KernelSU kernel मॉड्यूल में embed किया हुआ runner ये actions तब चलाता है जब first stage init कंट्रोल `/system/bin/init selinux_setup` को सौंपता है। इस समय `/metadata`, `/system` और `/vendor` माउंट हो चुके होते हैं और `/proc`, `/sys` तथा `/dev` उपलब्ध होते हैं, लेकिन अभी तक न कोई policy होती है, न property service और न ही ueventd। मॉड्यूल, मॉड्यूल ID के वर्णानुक्रम में प्रोसेस होते हैं।

#### preinit.conf {#preinit-conf}

हर लाइन में एक action। `#` से शुरू होने वाली लाइनें और ख़ाली लाइनें नज़रअंदाज़ की जाती हैं। Arguments को blank (ख़ाली जगह) से अलग किया जाता है; किसी argument के अंदर blank रखने के लिए double quotes इस्तेमाल करें, और literal quote या backslash के लिए `\"` / `\\`। Variables expand **नहीं** किए जाते। Relative path मॉड्यूल की preinit डायरेक्टरी के relative होते हैं। एक लाइन ज़्यादा से ज़्यादा 4 KB और फ़ाइल ज़्यादा से ज़्यादा 64 KB की हो सकती है।

| Action | Syntax | मतलब |
|---|---|---|
| `insmod` | `insmod <ko> [params...]` | एक kernel module लोड करता है। Undefined symbols को kernel के kallsyms में खोजकर `init_module` से पहले bind किया जाता है, इसलिए module non-exported symbols इस्तेमाल कर सकता है; जिस module को ऐसी binding की ज़रूरत नहीं होती, उसे `finit_module` से लोड किया जाता है। Parameters को space से जोड़ा जाता है |
| `exec` | `exec [-t <ms>] <prog> [args...]` | एक प्रोग्राम चलाता है और उसके पूरा होने का इंतज़ार करता है। Non-zero exit status का मतलब failure है। डिफ़ॉल्ट रूप से 5000 ms के बाद इसे kill कर दिया जाता है |
| `write` | `write <path> <content>` | किसी मौजूदा फ़ाइल में `content` लिखता है, अंत में newline जोड़े बिना। यह procfs/sysfs के लिए है |

किसी action का failure नज़रअंदाज़ करने के लिए उसके बाद `?` जोड़ें। इसके अलावा कोई भी action फ़ेल होने पर **उसी** मॉड्यूल के बाक़ी actions रुक जाते हैं; अगला मॉड्यूल फिर भी चलता है।

```txt
# preinit/preinit.conf
insmod   kmod/foo.ko  debug=1 name="a b"
insmod?  kmod/optional.ko
exec -t 10000  bin/fixup --flag
write    /proc/sys/kernel/printk_devkmsg on
```

`exec` से शुरू किए गए प्रोग्राम root के रूप में, पूरी capabilities के साथ और बिना किसी SELinux पाबंदी के चलते हैं। उनकी working directory मॉड्यूल की preinit डायरेक्टरी होती है, stdin `/dev/null` होता है, और stdout/stderr को लाइन-दर-लाइन `ksu_preinit[<MODID>]:` prefix के साथ kernel log में भेजा जाता है। Environment में सिर्फ़ `KSU=true`, `KSU_PREINIT=1`, `MODID`, `PREINIT_DIR` और `PATH=/system/bin:/vendor/bin` होते हैं।

::: warning सीमाएँ
- कोई shell नहीं होता: सिर्फ़ **statically linked** प्रोग्राम काम करते हैं, `/apex` अभी माउंट नहीं हुआ होता।
- `/dev` में सिर्फ़ वही nodes होते हैं जो first stage init ने बनाए हैं; ueventd चल नहीं रहा होता।
- Firmware loader के पास userspace fallback नहीं होता; firmware सीधे `/vendor/firmware` और ऐसे ही दूसरे path से लोड होने लायक़ होना चाहिए।
- Properties न पढ़ी जा सकती हैं, न सेट की जा सकती हैं।
- सिर्फ़ first stage के vendor modules लोड होते हैं। जो `.ko`, vendor_dlkm (second stage में लोड होने वाले) के symbols पर निर्भर है, वह लोड नहीं हो पाता।
- कुछ भी चलता नहीं रह सकता: preinit ख़त्म होने पर बचे हुए सभी प्रोसेस kill कर दिए जाते हैं। पूरा preinit चरण 30 सेकंड तक सीमित है।
- बदलाव **अगले बूट** पर लागू होते हैं; hot install में preinit नहीं चलता।
- डायरेक्टरी और `preinit.conf` (और इस्तेमाल होने वाली `.ko` / प्रोग्राम फ़ाइलें) का owner root होना चाहिए और वे group या others के लिए writable नहीं होनी चाहिए। कॉपी करते समय ksud इसका ध्यान रखता है।
- ksud हर फ़ाइल के permission bits बनाए रखता है (group/other write को छोड़कर)। इंस्टॉलर मॉड्यूल फ़ाइलों को `0644` पर सेट करता है, इसलिए `exec` से चलने वाले प्रोग्राम के लिए `customize.sh` में `set_perm $MODPATH/preinit/bin/xxx 0 0 0755` ज़रूरी है।
:::

#### /metadata पर जगह {#space-on-metadata}

`/metadata` छोटा होता है (अक्सर लगभग 10 MB) और इसमें encryption keys तथा OTA state भी रहते हैं। इसलिए ksud कम से कम 8 MB ख़ाली रखता है और preinit के लिए ज़्यादा से ज़्यादा 4 MB इस्तेमाल करता है। मॉड्यूल, मॉड्यूल ID के वर्णानुक्रम में कॉपी किए जाते हैं; जो मॉड्यूल इसमें नहीं समाता, उसे पूरी तरह छोड़ दिया जाता है, और इंस्टॉलर एक चेतावनी दिखाता है। नतीजा इस कमांड से जाँचें:

```sh
ksud module preinit status
```

#### Bootloop से सुरक्षा {#bootloop-protection}

कोई भी action चलाने से पहले runner एक boot counter बढ़ाता है, जिसे बूट पूरा होने पर ksud clear कर देता है। लगातार 3 ऐसे बूट के बाद जो पूरे नहीं हुए, preinit को छोड़ दिया जाता है और वह तब तक disabled रहता है जब तक किसी मॉड्यूल की preinit सामग्री नहीं बदलती या आप यह कमांड नहीं चलाते:

```sh
ksud module preinit reset
```

preinit charger mode में भी नहीं चलता, और safe mode सभी मॉड्यूल को disable कर देता है, जिससे अगले बूट के लिए उनकी preinit सामग्री हट जाती है। Bootloop से मैन्युअली बाहर निकलने के लिए, Recovery से `/metadata/vold/ksu/preinit` (या `/metadata/watchdog/ksu/preinit`, `/metadata/ksu/preinit`, जो भी मौजूद हो) डिलीट करें, या stock image को `fastboot boot` करके उसे वहाँ से डिलीट करें।

::: tip
- preinit **late-load mode** में और उन डिवाइस पर **उपलब्ध नहीं है** जो two stage init इस्तेमाल नहीं करते (Android 10 से पहले system-as-root के साथ लॉन्च हुए डिवाइस)।
- जब चल रहा kernel preinit नहीं चलाता (late-load mode, `preinit=0`, या इसके बिना बिल्ड किया गया kernel), तब ksud `/metadata` में कुछ भी कॉपी नहीं करता और `ksud module preinit status` मॉड्यूल को `unsupported` बताता है।
- KernelSU kernel मॉड्यूल के `preinit=0` पैरामीटर से preinit को पूरी तरह बंद किया जा सकता है; `ksud boot-patch` / `boot-patch-v2` इसे `--no-preinit` के ज़रिए सेट करते हैं।
- जो कोई भी `/metadata` में लिख सकता है, वह इतने शुरुआती चरण में कोड चला सकता है। सिर्फ़ वही मॉड्यूल इंस्टॉल करें जिन पर आपको भरोसा हो।
:::

## मॉड्यूल इंस्टॉलर {#module-installer}

KernelSU मॉड्यूल इंस्टॉलर, ZIP फ़ाइल में पैक किया गया एक KernelSU मॉड्यूल होता है जिसे KernelSU मैनेजर में फ़्लैश किया जा सकता है। सबसे सरल KernelSU मॉड्यूल इंस्टॉलर बस ZIP फ़ाइल के रूप में पैक किया गया एक KernelSU मॉड्यूल ही है।

```txt
module.zip
│
├── customize.sh                       <--- (वैकल्पिक, विवरण आगे दिया गया है)
│                                           इस स्क्रिप्ट को update-binary द्वारा source किया जाएगा
├── ...
├── ...  /* मॉड्यूल की बाक़ी फ़ाइलें */
│
```

::: warning
KernelSU मॉड्यूल को custom Recovery में इंस्टॉल **नहीं** किया जा सकता!
:::

### कस्टमाइज़ेशन {#customization}

अगर आपको मॉड्यूल की इंस्टॉलेशन प्रक्रिया कस्टमाइज़ करनी है, तो आप चाहें तो इंस्टॉलर में `customize.sh` नाम की एक स्क्रिप्ट बना सकते हैं। सभी फ़ाइलें extract हो जाने और डिफ़ॉल्ट permissions तथा secontext लागू हो जाने के बाद, मॉड्यूल इंस्टॉलर स्क्रिप्ट इस स्क्रिप्ट को **source** करेगी (execute नहीं करेगी)। यह तब बहुत काम आता है जब आपके मॉड्यूल को डिवाइस के ABI के हिसाब से अतिरिक्त सेटअप चाहिए, या आपको मॉड्यूल की कुछ फ़ाइलों के लिए ख़ास permissions/secontext सेट करने हों।

अगर आप इंस्टॉलेशन प्रक्रिया को पूरी तरह अपने कंट्रोल में रखकर कस्टमाइज़ करना चाहते हैं, तो सभी डिफ़ॉल्ट इंस्टॉलेशन चरण छोड़ने के लिए `customize.sh` में `SKIPUNZIP=1` declare करें। ऐसा करने पर सब कुछ इंस्टॉल करने की ज़िम्मेदारी आपकी `customize.sh` की ही होगी।

`customize.sh` स्क्रिप्ट KernelSU के BusyBox `ash` shell में Standalone Mode चालू रखकर चलती है। इसमें ये variables और functions उपलब्ध हैं:

#### Variables {#variables}

- `KSU` (bool): यह बताने वाला variable कि स्क्रिप्ट KernelSU environment में चल रही है; इस variable की वैल्यू हमेशा true होगी। आप इसका इस्तेमाल KernelSU और Magisk में फ़र्क़ करने के लिए कर सकते हैं।
- `KSU_VER` (string): फ़िलहाल इंस्टॉल KernelSU की वर्शन string (जैसे `v0.4.0`)।
- `KSU_VER_CODE` (int): फ़िलहाल इंस्टॉल KernelSU का userspace में वर्शन कोड (जैसे `10672`)।
- `KSU_KERNEL_VER_CODE` (int): फ़िलहाल इंस्टॉल KernelSU का kernel space में वर्शन कोड (जैसे `10672`)।
- `BOOTMODE` (bool): KernelSU में हमेशा `true` रहता है।
- `MODPATH` (path): वह path जहाँ आपके मॉड्यूल की फ़ाइलें इंस्टॉल होनी चाहिए।
- `TMPDIR` (path): वह जगह जहाँ आप फ़ाइलें अस्थायी रूप से रख सकते हैं।
- `ZIPFILE` (path): आपके मॉड्यूल की इंस्टॉलेशन ZIP।
- `ARCH` (string): डिवाइस का CPU architecture। वैल्यू `arm`, `arm64`, `x86` या `x64` में से कोई एक होती है।
- `IS64BIT` (bool): अगर `$ARCH` `arm64` या `x64` है, तो `true`।
- `API` (int): डिवाइस का API level (Android वर्शन) (जैसे Android 6.0 के लिए `23`)।
- `KSU_UAPI_VER` (int): KernelSU userspace (ksud) का UAPI वर्शन (जैसे `2`)। kernel driver में breaking changes होने पर यह वर्शन बढ़ाया जाता है, और मॉड्यूल इसका इस्तेमाल compatibility जाँचने के लिए कर सकते हैं।
- `KSU_RUNTIME_MODE` (string): KernelSU का मौजूदा runtime mode। संभावित वैल्यू हैं `built-in` (यानी GKI mode, kernel में ही compile किया हुआ), `lkm` (बूट के समय kernel module के रूप में लोड किया हुआ), या `late-load` (बूट के बाद kernel module के रूप में लोड किया हुआ)।
- `KSU_LATE_LOAD` (int?): अगर KernelSU बूट के बाद late-load हुआ है, तो यह variable `1` पर सेट होता है; वरना यह सेट नहीं होता।
- `KSU_HAS_HOT_INSTALL` (bool): अगर इंस्टॉलर [hot install](#hot-install) सपोर्ट करता है, तो `true`।

::: warning
KernelSU में `MAGISK_VER_CODE` हमेशा `25200` होता है और `MAGISK_VER` हमेशा `v25.2`। कृपया इन दोनों variables का इस्तेमाल यह तय करने के लिए न करें कि KernelSU चल रहा है या नहीं।
:::

#### Functions {#functions}

```txt
ui_print <msg>
    console पर <msg> प्रिंट करता है
    'echo' इस्तेमाल करने से बचें, क्योंकि वह custom recovery के console में नहीं दिखेगा

abort <msg>
    console पर error message <msg> प्रिंट करता है और इंस्टॉलेशन को समाप्त कर देता है
    'exit' इस्तेमाल करने से बचें, क्योंकि वह समाप्ति के cleanup चरणों को छोड़ देगा

set_perm <target> <owner> <group> <permission> [context]
    अगर [context] सेट नहीं है, तो डिफ़ॉल्ट "u:object_r:system_file:s0" है
    यह function इन कमांड का shorthand है:
       chown owner.group target
       chmod permission target
       chcon context target

set_perm_recursive <directory> <owner> <group> <dirpermission> <filepermission> [context]
    अगर [context] सेट नहीं है, तो डिफ़ॉल्ट "u:object_r:system_file:s0" है
    <directory> की सभी फ़ाइलों के लिए यह कॉल करेगा:
       set_perm file owner group filepermission context
    <directory> की सभी डायरेक्टरी के लिए (ख़ुद उसे मिलाकर) यह कॉल करेगा:
       set_perm dir owner group dirpermission context
```

### Hot install {#hot-install}

डिफ़ॉल्ट रूप से, नया इंस्टॉल या अपडेट किया गया मॉड्यूल `/data/adb/modules_update` में stage किया जाता है और रीबूट के बाद ही लागू होता है। अगर आपका मॉड्यूल ऐसी किसी चीज़ पर निर्भर नहीं है जो सिर्फ़ बूट के समय होती है, तो `customize.sh` KernelSU से उसे तुरंत लागू करने को कह सकती है:

```sh
# customize.sh
export MODULE_HOT_INSTALL_REQUEST=true
# वैकल्पिक: आपके मॉड्यूल की एक स्क्रिप्ट, जो नया वर्शन लागू हो जाने पर चलाई जाएगी
export MODULE_HOT_RUN_SCRIPT=hotinstall.sh
```

इस request का मूल्यांकन इंस्टॉल के समय होता है, इसलिए रीबूट की ज़रूरत है या नहीं, यह मॉड्यूल ख़ुद तय करता है; उदाहरण के लिए, hot install की request सिर्फ़ तब करना जब नया वर्शन अपनी `system` फ़ाइलें नहीं बदलता।

जब इंस्टॉलर (`customize.sh` और metamodule की `metainstall.sh` समेत) सफलतापूर्वक पूरा हो जाता है, तो KernelSU:

1. `/data/adb/modules/<id>` को नए वर्शन से replace करता है। पुरानी डायरेक्टरी को किनारे हटा दिया जाता है और वह अगले बूट पर ही डिलीट होती है, इसलिए पुराने वर्शन को अब भी इस्तेमाल कर रहे प्रोसेस और mounts तब तक काम करते रहते हैं।
2. मॉड्यूल की `sepolicy.rule` लोड करता है। नियम सिर्फ़ जोड़े ही जाते हैं, इसलिए नए वर्शन में हटाए गए नियम अगले रीबूट तक सक्रिय रहते हैं।
3. `MODULE_HOT_RUN_SCRIPT` चलाता है, जो मॉड्यूल डायरेक्टरी के relative एक path है, और इसे boot स्क्रिप्ट की तरह ही चलाया जाता है: global mount namespace में, स्क्रिप्ट की डायरेक्टरी को working directory बनाकर। इसका आउटपुट इंस्टॉलर में दिखाया जाता है, stdin `/dev/null` होता है और `SIGPIPE` को ignore किया जाता है, इसलिए इंस्टॉलर के बंद हो जाने पर background प्रोसेस kill नहीं होते। इंस्टॉलर इसके लिए ज़्यादा से ज़्यादा 30 सेकंड इंतज़ार करता है; लंबे समय तक चलने वाली services को background में शुरू करें। अगर स्क्रिप्ट मौजूद नहीं है, तो उसे छोड़ दिया जाता है।
4. पीछे कोई `update` फ़्लैग नहीं छोड़ता, इसलिए मैनेजर रीबूट के लिए नहीं कहता।

`sepolicy.rule` लोड होने में विफलता, या स्क्रिप्ट के फ़ेल होने या timeout होने पर भी मॉड्यूल hot install ही रहता है; इंस्टॉलर का आउटपुट देखें।

किसी भी इंस्टॉल की तरह, यह मॉड्यूल को enable कर देता है, भले ही पिछला वर्शन disabled रहा हो।

तुरंत लागू होने वाली चीज़ें: मॉड्यूल की फ़ाइलें ख़ुद, WebUI, `action.sh` और `module.prop` की जानकारी।

सिर्फ़ अगले बूट पर लागू होने वाली चीज़ें: `system` और दूसरी पार्टीशन डायरेक्टरी के अंदर की फ़ाइलें (जिन्हें metamodule माउंट करता है), `system.prop`, `initrc`, `preinit`, और `post-fs-data.sh`, `post-mount.sh`, `service.sh` तथा `boot-completed.sh` चरण। Hot install के दौरान इन्हें **नहीं** चलाया जाता, लेकिन ये हमेशा की तरह हर बूट पर चलते रहते हैं। अगर आपको इनका असर अभी चाहिए, तो वह काम `MODULE_HOT_RUN_SCRIPT` में करें, जैसे अपनी service शुरू करके या `resetprop` कॉल करके।

पुराने वर्शन को आपके लिए रोका नहीं जाता, और अपडेट पर `uninstall.sh` नहीं चलती। अगर आपका मॉड्यूल कोई daemon चलाता है, तो `MODULE_HOT_RUN_SCRIPT` को नया instance शुरू करने से पहले पुराने instance को रोक देना चाहिए।

इन स्थितियों में KernelSU मॉड्यूल को अगले रीबूट पर लागू करने के तरीक़े पर लौट जाता है (fallback) और इसका कारण प्रिंट करता है:

- इंस्टॉल किया जा रहा मॉड्यूल एक metamodule है।
- डिवाइस safe mode में है।
- `MODULE_HOT_RUN_SCRIPT` मॉड्यूल के अंदर की किसी फ़ाइल का relative path नहीं है (मॉड्यूल के बाहर की ओर इशारा करने वाले symlink अस्वीकार कर दिए जाते हैं)।
- मॉड्यूल डायरेक्टरी को replace नहीं किया जा सकता।

## Boot स्क्रिप्ट {#boot-scripts}

KernelSU में, स्क्रिप्ट को उनके चलने के mode के आधार पर दो प्रकारों में बाँटा गया है: post-fs-data mode और late_start service mode।

- post-fs-data mode
  - यह चरण BLOCKING है। Execution पूरा होने तक, या 10 सेकंड बीतने तक, बूट प्रक्रिया रुकी रहती है।
  - स्क्रिप्ट किसी भी मॉड्यूल के माउंट होने से पहले चलती हैं। इससे मॉड्यूल डेवलपर माउंट होने से पहले अपने मॉड्यूल को डायनामिक रूप से एडजस्ट कर सकता है।
  - यह चरण Zygote के शुरू होने से पहले आता है, यानी Android की लगभग हर चीज़ से पहले।
  - **चेतावनी:** `setprop` इस्तेमाल करने से बूट प्रक्रिया में deadlock हो जाएगा! इसकी जगह `resetprop -n <prop_name> <prop_value>` इस्तेमाल करें।
  - **इस mode में स्क्रिप्ट सिर्फ़ तभी चलाएँ जब ज़रूरी हो**।
- late_start service mode
  - यह चरण NON-BLOCKING है। आपकी स्क्रिप्ट बाक़ी बूट प्रक्रिया के साथ parallel में चलती है।
  - **ज़्यादातर स्क्रिप्ट चलाने के लिए यही चरण सुझाया जाता है**।

KernelSU में, startup स्क्रिप्ट को उनकी स्टोरेज लोकेशन के आधार पर दो प्रकारों में बाँटा गया है: general स्क्रिप्ट और मॉड्यूल स्क्रिप्ट।

- General स्क्रिप्ट
  - इन्हें `/data/adb/post-fs-data.d`, `/data/adb/service.d`, `/data/adb/post-mount.d` या `/data/adb/boot-completed.d` में रखा जाता है।
  - ये सिर्फ़ तभी चलती हैं जब स्क्रिप्ट executable के रूप में सेट हो (`chmod +x script.sh`)।
  - `post-fs-data.d` की स्क्रिप्ट post-fs-data mode में चलती हैं, और `service.d` की स्क्रिप्ट late_start service mode में चलती हैं।
  - मॉड्यूल को इंस्टॉलेशन के दौरान general स्क्रिप्ट **नहीं** जोड़नी चाहिए।
- मॉड्यूल स्क्रिप्ट
  - इन्हें मॉड्यूल के अपने फ़ोल्डर में रखा जाता है।
  - ये सिर्फ़ तभी चलती हैं जब मॉड्यूल enabled हो।
  - `post-fs-data.sh` post-fs-data mode में चलती है, `service.sh` late_start service mode में चलती है, `boot-completed.sh` बूट पूरा होने पर चलती है, और `post-mount.sh` OverlayFS माउंट होने पर चलती है।

सभी boot स्क्रिप्ट KernelSU के BusyBox `ash` shell में Standalone Mode चालू रखकर चलेंगी।

### Boot स्क्रिप्ट की प्रक्रिया की व्याख्या {#boot-scripts-process-explanation}

नीचे Android की संबंधित बूट प्रक्रिया दी गई है (कुछ हिस्से छोड़ दिए गए हैं), जिसमें KernelSU के काम भी शामिल हैं (शुरुआत में asterisk के साथ); इससे आपको इन मॉड्यूल स्क्रिप्ट का मक़सद बेहतर ढंग से समझने में मदद मिलेगी:

```txt
0. Bootloader (nothing on screen)
load patched boot.img
load kernel:
    - GKI mode: GKI kernel with KernelSU integrated
    - LKM mode: stock kernel
...

1. kernel exec init (OEM logo on screen):
    - GKI mode: stock init
    - LKM mode: exec ksuinit, insmod kernelsu.ko, exec stock init
mount /dev, /dev/pts, /proc, /sys, etc.
  *preinit: before loading SELinux policy, the kernel runs modules' preinit.conf
property-init -> read default props
read init.rc
  *initrc injection: Kernel hook appends KernelSU core RC and module modules.rc to init.rc
...
early-init -> init -> late_init
early-fs
   start vold
fs
  mount /vendor, /system, /persist, etc.
post-fs-data
  *safe mode check
  *execute general scripts in post-fs-data.d/
  *load sepolicy.rule
  *execute metamodule's post-fs-data.sh (if exists)
  *execute module scripts post-fs-data.sh
    **(Zygisk)./bin/zygisk-ptrace64 monitor
  *(pre)load system.prop (same as resetprop -n)
  *execute metamodule's metamount.sh (mounts all modules)
  *execute general scripts in post-mount.d/
  *execute metamodule's post-mount.sh (if exists)
  *execute module scripts post-mount.sh
zygote-start
load_all_props_action
  *execute resetprop (actual set props for resetprop with -n option)
... -> boot
  class_start core
    start-service logd, console, vold, etc.
  class_start main
    start-service adb, netd (iptables), zygote, etc.

2. kernel2user init (ROM animation on screen, start by service bootanim)
*execute general scripts in service.d/
*execute metamodule's service.sh (if exists)
*execute module scripts service.sh
*set props for resetprop without -p option
  **(Zygisk) hook zygote (start zygiskd)
  **(Zygisk) mount zygisksu/module.prop
start system apps (autostart)
...
boot complete (broadcast ACTION_BOOT_COMPLETED event)
*execute general scripts in boot-completed.d/
*execute metamodule's boot-completed.sh (if exists)
*execute module scripts boot-completed.sh

3. User operable (lock screen)
input password to decrypt /data/data
*actual set props for resetprop with -p option
start user apps (autostart)
```

अगर आपकी Android Init Language में दिलचस्पी है, तो इसका [दस्तावेज़](https://android.googlesource.com/platform/system/core/+/master/init/README.md) पढ़ने की सलाह दी जाती है।

## Late-load mode {#late-load-mode}

ऊपर बताए गए standard boot flow के अलावा, KernelSU LKM (Loadable Kernel Module) वाली स्थितियों के लिए एक **late-load mode** सपोर्ट करता है। इस mode में KernelSU kernel मॉड्यूल init प्रक्रिया के दौरान नहीं, बल्कि **सिस्टम के पूरी तरह बूट हो जाने के बाद** लोड होता है।

### Late-load कब होता है? {#when-does-late-load-happen}

Late-load, `ksud late-load` कमांड चलाने से ट्रिगर होता है। यह कमांड:

1. मौजूदा KMI वर्शन का पता लगाती है और embedded assets से उसके अनुरूप `kernelsu.ko` लोड करती है।
2. मॉड्यूल initialization (SELinux नियम, allowlist, features आदि) करती है, जो आम तौर पर बूट के दौरान होता है।

चूँकि सिस्टम पहले से पूरी तरह चल रहा होता है, इसलिए बूट के समय वाले कुछ मैकेनिज़्म उपलब्ध नहीं होते या उनकी ज़रूरत नहीं होती।

### Standard boot से अंतर {#differences-from-standard-boot}

| व्यवहार | Standard boot | Late-load mode |
|----------|:---:|:---:|
| Kernel मॉड्यूल init (PID 1) द्वारा लोड होता है | हाँ | नहीं (बूट के बाद लोड होता है) |
| initrc injection (मॉड्यूल की `.rc` फ़ाइलें init.rc में) | हाँ | उपलब्ध नहीं |
| preinit (मॉड्यूल का `preinit/preinit.conf`) | हाँ | उपलब्ध नहीं |
| ksud के लिए kprobe hooks (execve/read/fstat/input) | हाँ | छोड़ दिया जाता है |
| Safe mode detection (volume key) | हाँ | हमेशा disabled |
| Boot log capture (logcat/dmesg) | हाँ | छोड़ दिया जाता है |
| Magisk के साथ coexistence की जाँच | हाँ | छोड़ दिया जाता है |
| kernel को `post-fs-data` event की सूचना | हाँ | छोड़ दिया जाता है |
| kernel को `boot-completed` event की सूचना | हाँ | init के दौरान सीधे सेट किया जाता है |
| `post-fs-data.sh` / `post-fs-data.d/` स्क्रिप्ट | हाँ | `late-load` चरण से बदल दिया जाता है |
| `system.prop` की लोडिंग | हाँ | हाँ |
| OverlayFS माउंट (metamodule) | हाँ | हाँ |
| `post-mount.sh` / `post-mount.d/` स्क्रिप्ट | हाँ | हाँ |
| `service.sh` / `service.d/` स्क्रिप्ट | हाँ | हाँ |
| `boot-completed.sh` / `boot-completed.d/` स्क्रिप्ट | हाँ | हाँ |
| `KSU_LATE_LOAD` environment variable | सेट नहीं | `1` पर सेट |
| Kernel info फ़्लैग `0x4` | सेट नहीं | सेट |

### स्क्रिप्ट के चलने का क्रम {#script-execution-order}

Late-load mode में स्क्रिप्ट के चलने का क्रम यह है:

```txt
ksud late-load:
  1. Load kernelsu.ko (if not already loaded)
  2. Extract binaries, handle module updates, load SELinux rules, init features
  3. Execute late-load.d/ and module late-load scripts (blocking)
  4. Load system.prop (resetprop -n)
  5. Execute metamodule mount script (OverlayFS)
  6. Execute post-mount.d/ and module post-mount.sh (blocking)
  7. Execute service.d/ and module service.sh (non-blocking)
  8. Execute boot-completed.d/ and module boot-completed.sh (non-blocking)
```

### Late-load के लिए ख़ास स्क्रिप्ट {#late-load-specific-scripts}

मॉड्यूल एक `late-load.sh` स्क्रिप्ट दे सकते हैं, जो `post-fs-data.sh` के विकल्प के रूप में **सिर्फ़** late-load mode में चलती है। यह स्क्रिप्ट OverlayFS माउंट होने से पहले चलती है, ठीक वैसे ही जैसे standard flow में `post-fs-data.sh`।

इसके अलावा, इस चरण में चलाने के लिए general स्क्रिप्ट `/data/adb/late-load.d/` में रखी जा सकती हैं।

### स्क्रिप्ट में late-load mode का पता लगाना {#detecting-late-load-mode-in-scripts}

मॉड्यूल `KSU_LATE_LOAD` environment variable की जाँच करके late-load mode का पता लगा सकते हैं:

```sh
if [ "$KSU_LATE_LOAD" = "1" ]; then
    # late-load mode में चल रहा है
    echo "Late-load mode detected"
fi
```

इससे मॉड्यूल अपने व्यवहार को उसी हिसाब से बदल सकते हैं, जैसे उन ऑपरेशन को छोड़ देना जो सिर्फ़ शुरुआती बूट के दौरान ज़रूरी होते हैं।
