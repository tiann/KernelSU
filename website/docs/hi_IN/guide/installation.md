---
description: Android GKI डिवाइस पर KernelSU कैसे इंस्टॉल करें। डिवाइस सपोर्ट जाँचें, stock boot image का बैकअप लें, और LKM mode या GKI mode में इंस्टॉल करें।
---

# इंस्टॉलेशन {#installation}

## जाँचें कि आपका डिवाइस सपोर्टेड है या नहीं {#check-if-your-device-is-supported}

[GitHub Releases](https://github.com/tiann/KernelSU/releases) से KernelSU मैनेजर डाउनलोड करें और उसे अपने डिवाइस पर इंस्टॉल करें:

- अगर ऐप `Unsupported` दिखाता है, तो इसका मतलब है कि **आपको kernel ख़ुद compile करना होगा**; KernelSU आपको फ़्लैश करने के लिए boot.img फ़ाइल नहीं देता और न कभी देगा।
- अगर ऐप `Not installed` दिखाता है, तो आपका डिवाइस KernelSU द्वारा आधिकारिक रूप से सपोर्टेड है।

::: info
जिन डिवाइस पर `Unsupported` दिखता है, उनके लिए आप [अनौपचारिक रूप से सपोर्टेड डिवाइस](unofficially-support-devices.md) की सूची देख सकते हैं। आप kernel ख़ुद compile कर सकते हैं।
:::

## Stock boot.img का बैकअप लें {#backup-stock-boot-img}

फ़्लैश करने से पहले अपने stock boot.img का बैकअप लेना बेहद ज़रूरी है। अगर कभी bootloop आ जाए, तो आप fastboot से stock factory boot वापस फ़्लैश करके सिस्टम को हमेशा रिस्टोर कर सकते हैं।

::: warning
फ़्लैश करने से डेटा मिट सकता है। अगले चरण पर जाने से पहले यह चरण ठीक से पूरा कर लें! ज़रूरत हो तो आप अपने डिवाइस के पूरे डेटा का बैकअप भी ले सकते हैं।
:::

## ज़रूरी जानकारी {#necessary-knowledge}

### ADB और fastboot {#adb-and-fastboot}

इस ट्यूटोरियल में डिफ़ॉल्ट रूप से ADB और fastboot टूल इस्तेमाल किए जाएँगे, इसलिए अगर आप इनसे परिचित नहीं हैं, तो हमारी सलाह है कि पहले किसी सर्च इंजन की मदद से इनके बारे में जान लें।

### KMI {#kmi}

Kernel Module Interface (KMI): एक जैसे KMI वाले kernel वर्शन आपस में **compatible** होते हैं, और GKI में "general" का यही मतलब है; इसके उलट, अगर KMI अलग है, तो वे kernel एक-दूसरे के साथ compatible नहीं होते, और अपने डिवाइस से अलग KMI वाली kernel image फ़्लैश करने पर bootloop हो सकता है।

ख़ास तौर पर, GKI डिवाइस के लिए kernel वर्शन का फ़ॉर्मैट कुछ ऐसा होना चाहिए:

```txt
KernelRelease :=
Version.PatchLevel.SubLevel-AndroidRelease-KmiGeneration-suffix
w      .x         .y       -zzz           -k            -something
```

`w.x-zzz-k` ही KMI वर्शन है। उदाहरण के लिए, अगर किसी डिवाइस का kernel वर्शन `5.10.101-android12-9-g30979850fc20` है, तो उसका KMI `5.10-android12-9` है। सैद्धांतिक रूप से, वह उसी KMI वाले दूसरे kernel के साथ भी सामान्य रूप से बूट हो सकता है।

::: tip
ध्यान दें कि kernel वर्शन का SubLevel, KMI का हिस्सा नहीं है! यानी `5.10.101-android12-9-g30979850fc20` का KMI वही है जो `5.10.137-android12-9-g30979850fc20` का है!
:::

### Security patch level {#security-patch-level}

नए Android डिवाइस में anti-rollback मैकेनिज़्म हो सकते हैं, जो पुराने security patch level वाली boot image को फ़्लैश होने से रोकते हैं। उदाहरण के लिए, अगर आपके डिवाइस का kernel `5.10.101-android12-9-g30979850fc20` है और security patch level `2023-11` है, तो KMI से मेल खाने वाला kernel फ़्लैश करने पर भी, अगर उसका security patch level `2023-11` से पुराना (जैसे `2023-06`) है, तो bootloop हो सकता है।

इसलिए KMI के साथ compatibility बनाए रखने के लिए सबसे नए security patch level वाले kernel को प्राथमिकता दी जाती है।

### Kernel वर्शन बनाम Android वर्शन {#kernel-version-vs-android-version}

कृपया ध्यान दें: **Kernel वर्शन और Android वर्शन का एक जैसा होना ज़रूरी नहीं है!**

अगर आपको दिखे कि आपका kernel वर्शन `android12-5.10.101` है, लेकिन आपके Android सिस्टम का वर्शन Android 13 या कुछ और है, तो हैरान न हों, क्योंकि Android सिस्टम का वर्शन नंबर और Linux kernel का वर्शन नंबर एक जैसा होना ज़रूरी नहीं है। Linux kernel का वर्शन नंबर आम तौर पर उस Android वर्शन से मेल खाता है जो **डिवाइस के साथ शिपिंग के समय** आया था। बाद में Android सिस्टम अपग्रेड होने पर भी kernel वर्शन आम तौर पर नहीं बदलता। इसलिए कुछ भी फ़्लैश करने से पहले **हमेशा kernel वर्शन को ही आधार मानें!**

## परिचय {#introduction}

GKI डिवाइस पर KernelSU ऐतिहासिक रूप से दो running mode सपोर्ट करता रहा है:

1. `LKM`: मूल kernel को बदले बिना, **Loadable Kernel Module** (LKM) को डिवाइस के kernel में लोड करना।
2. `GKI`: डिवाइस के मूल kernel को **Generic Kernel Image** (GKI) से बदल देना।

::: warning
KernelSU v3.0 से GKI image mode का आधिकारिक सपोर्ट और रिलीज़ वितरण बंद कर दिया गया है। KernelSU की मौजूदा रिलीज़ में फ़्लैश के लिए तैयार `boot.img` फ़ाइलों की जगह LKM artifacts दिए जाते हैं। सामान्य इंस्टॉलेशन के लिए LKM mode इस्तेमाल करें। इस पेज पर आगे दिए गए GKI निर्देश सिर्फ़ उन यूज़र्स के लिए पुराने (legacy) संदर्भ के तौर पर रखे गए हैं जो अपनी kernel image ख़ुद बिल्ड और मेंटेन करते हैं।
:::

नीचे के सेक्शन संदर्भ के लिए दोनों mode समझाते हैं, लेकिन KernelSU की मौजूदा रिलीज़ के लिए सपोर्टेड इंस्टॉलेशन तरीक़ा LKM ही है।

### LKM mode {#lkm-mode}

LKM mode में डिवाइस का मूल kernel बदला नहीं जाता, बल्कि loadable kernel module को डिवाइस के kernel में लोड किया जाता है। LKM mode के फ़ायदे ये हैं:

1. डिवाइस का मूल kernel नहीं बदलता। अगर आपको डिवाइस के मूल kernel की कोई ख़ास ज़रूरत है, या आप किसी third-party kernel के साथ KernelSU इस्तेमाल करना चाहते हैं, तो आप LKM mode इस्तेमाल कर सकते हैं।
2. अपग्रेड और OTA ज़्यादा आसान हैं। KernelSU अपग्रेड करते समय आप मैन्युअली फ़्लैश किए बिना सीधे मैनेजर में इंस्टॉल कर सकते हैं। सिस्टम OTA के बाद आप मैन्युअल फ़्लैशिंग के बिना इसे सीधे दूसरे slot में इंस्टॉल कर सकते हैं।
3. कुछ ख़ास स्थितियों के लिए उपयुक्त है। उदाहरण के लिए, LKM को अस्थायी root अनुमति के साथ भी लोड किया जा सकता है। चूँकि इसमें boot पार्टीशन बदलने की ज़रूरत नहीं होती, इसलिए यह AVB को ट्रिगर नहीं करता और डिवाइस brick नहीं होता।
4. LKM को अस्थायी रूप से अनइंस्टॉल किया जा सकता है। अगर आप root एक्सेस को कुछ समय के लिए बंद करना चाहते हैं, तो LKM को अनइंस्टॉल कर सकते हैं। इस प्रक्रिया में न पार्टीशन फ़्लैश करने की ज़रूरत है, न ही डिवाइस रीबूट करने की। अगर आप root दोबारा चालू करना चाहते हैं, तो बस डिवाइस रीबूट कर दें।

### GKI mode {#gki-mode}

ऐतिहासिक रूप से, GKI mode मूल kernel को एक compatible Generic Kernel Image से बदल देता था। KernelSU अब फ़्लैश के लिए तैयार GKI image न तो प्रकाशित करता है और न ही उन्हें आधिकारिक रूप से सपोर्ट करता है। इस mode के ऐतिहासिक फ़ायदे ये थे:

1. व्यापक रूप से काम करता है और ज़्यादातर डिवाइस के लिए उपयुक्त है। उदाहरण के लिए, KNOX चालू Samsung डिवाइस पर LKM mode काम नहीं कर सकता। कुछ कम प्रचलित, मॉडिफ़ाइड डिवाइस भी हैं जो सिर्फ़ GKI mode ही इस्तेमाल कर सकते हैं।
2. इसे आधिकारिक firmware पर निर्भर हुए बिना इस्तेमाल किया जा सकता है, और आधिकारिक firmware अपडेट का इंतज़ार करने की ज़रूरत नहीं है; जब तक KMI एक जैसा है, इसे इस्तेमाल किया जा सकता है।

### कौन-सा चुनें? {#which-one}

KernelSU की मौजूदा रिलीज़ के लिए, अगर आपका डिवाइस LKM mode सपोर्ट करता है तो उसी का इस्तेमाल करें। KernelSU अब फ़्लैश के लिए तैयार GKI `boot.img` फ़ाइलें प्रकाशित नहीं करता। Emulator, WSA, Waydroid और GKI image के दूसरे यूज़र्स को KernelSU ख़ुद बिल्ड करके किसी उपयुक्त kernel में इंटीग्रेट करना होगा।

## LKM इंस्टॉलेशन {#lkm-installation}

### आधिकारिक firmware हासिल करें {#get-the-official-firmware}

LKM mode इस्तेमाल करने के लिए आपको आधिकारिक firmware हासिल करना होगा और उसी के आधार पर पैच करना होगा। अगर आप third-party kernel इस्तेमाल करते हैं, तो उस third-party kernel के `boot.img` को आधिकारिक firmware की तरह इस्तेमाल कर सकते हैं।

अपने डिवाइस के आधिकारिक firmware से stock boot image निकालें। अगर आपके पास पहले से root है या अस्थायी root का कोई दूसरा ज़रिया है, तो मैनेजर **Direct install** इस्तेमाल कर सकता है और आपको image मैन्युअली निकालने की ज़रूरत नहीं पड़ेगी। नहीं तो firmware से सही `boot.img` या `init_boot.img` निकालें और मैनेजर में **Select a file** इस्तेमाल करें।

LKM mode उस image को पैच करता है जिसमें generic ramdisk होता है। जिन डिवाइस में अलग `init_boot` पार्टीशन होता है (आम तौर पर Android 13 या उसके बाद के साथ लॉन्च हुए डिवाइस), उन पर `init_boot.img` पैच करें; बाक़ी पर `boot.img` पैच करें। टारगेट सिर्फ़ फ़िलहाल इंस्टॉल Android वर्शन देखकर न चुनें—डिवाइस और उसके stock firmware के पार्टीशन लेआउट को आधार बनाएँ।

### मैनेजर का इस्तेमाल करें {#use-the-manager}

मैनेजर खोलें, ऊपर दाएँ कोने में इंस्टॉलेशन आइकन पर टैप करें, और कई विकल्प दिखाई देंगे:

1. Select a file (फ़ाइल चुनें)। अगर आपके डिवाइस में root अधिकार नहीं हैं, तो आप यह विकल्प चुनकर अपना आधिकारिक firmware चुन सकते हैं। मैनेजर उसे अपने-आप पैच कर देगा। इसके बाद root अधिकार स्थायी रूप से पाने के लिए बस इस पैच की हुई फ़ाइल को फ़्लैश कर दें।
2. Direct install (सीधा इंस्टॉल)। अगर आपका डिवाइस पहले से rooted है, तो आप यह विकल्प चुन सकते हैं। मैनेजर अपने-आप आपके डिवाइस की जानकारी लेगा, सही stock boot image को पैच करेगा और उसे फ़्लैश कर देगा। KernelSU को अपग्रेड करने का मुख्य तरीक़ा भी यही है।
3. Install to inactive slot (निष्क्रिय slot में इंस्टॉल)। अगर आपका डिवाइस A/B पार्टीशन सपोर्ट करता है, तो आप यह विकल्प चुन सकते हैं। मैनेजर आधिकारिक firmware को अपने-आप पैच करके दूसरे पार्टीशन में इंस्टॉल कर देगा। यह तरीक़ा OTA के बाद वाले डिवाइस के लिए उपयुक्त है; OTA के बाद आप इसे सीधे दूसरे पार्टीशन में इंस्टॉल करें और फिर डिवाइस रीस्टार्ट कर दें।

:::tip Stock boot image का बैकअप लें
मैनेजर के "Direct install" का इस्तेमाल करने पर stock boot (या init_boot) image का बैकअप अपने-आप लिया जा सकता है, ताकि incremental OTA अपडेट के दौरान उसे अस्थायी रूप से रिस्टोर किया जा सके। ध्यान दें कि यह बैकअप तभी बनता है जब मौजूदा slot पहले से KernelSU द्वारा पैच न किया गया हो।
बैकअप image का SHA1 पैच की हुई boot image में स्टोर होता है, और बैकअप फ़ाइल `/data/adb/ksu/ksu_backup_$SHA1` पर सेव होती है।
जब आप मैनेजर का "Uninstall → Restore stock image" फ़ीचर इस्तेमाल करते हैं, तब अगर फ़िलहाल पैच की हुई image में दर्ज SHA1 से मेल खाने वाली बैकअप फ़ाइल मौजूद है, तो उसे सीधे रिस्टोर कर दिया जाएगा।
3.3.0 से, अगर आप बिना root के पहली बार KernelSU इंस्टॉल कर रहे हैं, तो "Select a file" से boot image पैच करने के बाद आप "Backup as stock image" चुन सकते हैं। ऐसे में बैकअप image मैनेजर के internal storage में रखी जाती है; पैच की हुई image को फ़्लैश और बूट करने के बाद पहली बार मैनेजर खोलने पर वह बैकअप अपने-आप `/data/adb/ksu` में चला जाएगा।
:::

### कमांड लाइन का इस्तेमाल करें {#use-the-command-line}

अगर आप मैनेजर इस्तेमाल नहीं करना चाहते, तो LKM को कमांड लाइन से भी इंस्टॉल कर सकते हैं। KernelSU का `ksud` टूल आधिकारिक firmware को जल्दी से पैच करने और फिर फ़्लैश करने में आपकी मदद कर सकता है।

यह टूल macOS, Linux और Windows सपोर्ट करता है। आप [GitHub Release](https://github.com/tiann/KernelSU/releases) से अपने लिए सही वर्शन डाउनलोड कर सकते हैं।

इस्तेमाल: `ksud boot-patch`; अलग-अलग विकल्पों के लिए आप कमांड लाइन की help देख सकते हैं।

```sh
oriole:/ # ksud boot-patch -h
Patch boot or init_boot images to apply KernelSU

Usage: ksud boot-patch [OPTIONS]

Options:
  -b, --boot <BOOT>              Boot image path. If not specified, it will try to find the boot image automatically
  -k, --kernel <KERNEL>          Kernel image path to be replaced
  -m, --module <MODULE>          LKM module path to be replaced. If not specified, the built-in module will be used
  -i, --init <INIT>              init to be replaced
  -u, --ota                      Will use another slot if the boot image is not specified
  -f, --flash                    Flash it to boot partition after patch
  -o, --out <OUT>                Output path. If not specified, the current directory will be used
      --magiskboot <MAGISKBOOT>  magiskboot path. If not specified, the built-in version will be used
      --kmi <KMI>                KMI version. If specified, the indicated KMI will be used
  -h, --help                     Print help
```

कुछ विकल्प जिन्हें समझाना ज़रूरी है:

1. `--magiskboot` विकल्प से magiskboot का path बताया जा सकता है। अगर यह नहीं दिया गया, तो ksud उसे environment variables में खोजेगा। अगर आपको नहीं पता कि magiskboot कहाँ से मिलेगा, तो [यहाँ](#patch-boot-image) देखें।
2. `--kmi` विकल्प से `KMI` वर्शन बताया जा सकता है। अगर आपके डिवाइस के kernel का नाम KMI specification के अनुसार नहीं है, तो आप इस विकल्प से उसे बता सकते हैं।

सबसे आम इस्तेमाल यह है:

```sh
ksud boot-patch -b <boot.img> --kmi android13-5.10
```

## Legacy GKI mode इंस्टॉलेशन {#legacy-gki-mode-installation}

::: warning
KernelSU v3.0 और उसके बाद के वर्शन GKI image-mode के `boot.img` artifacts को न तो आधिकारिक रूप से सपोर्ट करते हैं और न ही प्रकाशित करते हैं। आगे के सेक्शन पुराने GKI workflow को समझाते हैं और किसी पुरानी रिलीज़ या ऐसी kernel image के साथ काम करते समय अब भी उपयोगी हो सकते हैं जिसे आप ख़ुद बिल्ड और मेंटेन करते हैं। ये इंस्टॉलेशन का मौजूदा सुझाया गया तरीक़ा नहीं हैं।
:::

Legacy GKI workflow में fastboot, kernel फ़्लैश करने वाले ऐप्स, image को मैन्युअली repack करना और custom Recovery शामिल थे।

## GKI boot image से इंस्टॉल करें {#install-with-a-gki-boot-image}

यह सेक्शन तभी लागू होता है जब आपके पास पहले से KernelSU वाली कोई compatible GKI boot image हो, जैसे KernelSU की किसी पुरानी रिलीज़ की image या आपकी ख़ुद बिल्ड की हुई image। KernelSU की मौजूदा रिलीज़ फ़्लैश के लिए तैयार `boot.img` फ़ाइलें नहीं देतीं।

### सही boot.img ढूँढें {#find-proper-boot-img}

GKI boot image को डिवाइस के KMI, security patch की ज़रूरतों और boot-image लेआउट से मेल खाना चाहिए। अगर आप KernelSU की किसी पुरानी रिलीज़ की image इस्तेमाल कर रहे हैं, या अपनी ख़ुद बिल्ड की हुई image को repack कर रहे हैं, तो फ़्लैश करने से पहले इन सभी बातों को ध्यान से जाँच लें।

Kernel का compression फ़ॉर्मैट भी वही होना चाहिए जिसकी डिवाइस को अपेक्षा है (जैसे `lz4`, `gz` या uncompressed)। Incompatible image या compression फ़ॉर्मैट इस्तेमाल करने से bootloop हो सकता है।

::: info BOOT.IMG का COMPRESSION फ़ॉर्मैट
1. अपने मूल boot.img का compression फ़ॉर्मैट जानने के लिए आप magiskboot इस्तेमाल कर सकते हैं। इसके अलावा, आप कम्युनिटी के उन सदस्यों या डेवलपर्स से भी पूछ सकते हैं जिनके पास वही डिवाइस मॉडल है। साथ ही, kernel का compression फ़ॉर्मैट आम तौर पर नहीं बदलता, इसलिए अगर किसी फ़ॉर्मैट के साथ आपका डिवाइस ठीक से बूट हो गया है, तो आगे भी वही फ़ॉर्मैट आज़मा सकते हैं।
2. Xiaomi डिवाइस आम तौर पर `gz` या `uncompressed` इस्तेमाल करते हैं।
3. Pixel डिवाइस के लिए नीचे दिए गए निर्देशों का पालन करें:
:::

### boot.img को डिवाइस में फ़्लैश करें {#flash-boot-img-to-device}

`adb` से अपना डिवाइस कनेक्ट करें, फिर fastboot mode में जाने के लिए `adb reboot bootloader` चलाएँ, और KernelSU फ़्लैश करने के लिए यह कमांड इस्तेमाल करें:

```sh
fastboot flash boot boot.img
```

::: info
अगर आपका डिवाइस `fastboot boot` सपोर्ट करता है, तो आप पहले `fastboot boot boot.img` चलाकर boot.img से सिस्टम को बूट करके देख सकते हैं। अगर कुछ अनपेक्षित हो जाए, तो बूट करने के लिए डिवाइस को दोबारा रीस्टार्ट कर दें।
:::

### रीबूट {#reboot}

फ़्लैश पूरा होने के बाद आपको अपना डिवाइस रीबूट करना चाहिए:

```sh
fastboot reboot
```

## Kernel Flasher से इंस्टॉल करें {#install-with-kernel-flasher}

चरण:

1. AnyKernel3 ZIP डाउनलोड करें। अगर आपको नहीं पता कि कौन-सी फ़ाइल डाउनलोड करनी है, तो इस दस्तावेज़ में [KMI](#kmi) और [Security patch level](#security-patch-level) का विवरण ध्यान से पढ़ें।
2. Kernel Flasher ऐप खोलें, ज़रूरी root अनुमतियाँ दें, और दी गई AnyKernel3 ZIP को फ़्लैश करें।

इस तरीक़े के लिए Kernel Flasher ऐप के पास root अनुमति होनी चाहिए। इसके लिए आप ये तरीक़े अपना सकते हैं:

1. आपका डिवाइस rooted है। उदाहरण के लिए, आपने KernelSU इंस्टॉल कर रखा है और नए वर्शन पर अपग्रेड करना चाहते हैं, या आपने किसी दूसरे तरीक़े (जैसे Magisk) से root किया है।
2. अगर आपका डिवाइस rooted नहीं है लेकिन `fastboot boot boot.img` सपोर्ट करता है, तो आप KernelSU वाली कोई compatible image, जो आपने ख़ुद बिल्ड की हो या कहीं और से हासिल की हो, अस्थायी रूप से बूट कर सकते हैं और फिर kernel फ़्लैश करने वाले ऐप का इस्तेमाल कर सकते हैं। KernelSU की मौजूदा रिलीज़ ऐसी GKI image प्रकाशित नहीं करतीं।

इसके लिए इस्तेमाल किए जा सकने वाले कुछ kernel फ़्लैशिंग ऐप्स:

1. [Kernel Flasher](https://github.com/capntrips/KernelFlasher/releases)
2. [Franco Kernel Manager](https://play.google.com/store/apps/details?id=com.franco.kernel)
3. [Ex Kernel Manager](https://play.google.com/store/apps/details?id=flar2.exkernelmanager)

नोट: KernelSU को अपग्रेड करते समय यह तरीक़ा ज़्यादा सुविधाजनक है और इसे कंप्यूटर के बिना किया जा सकता है (पहले बैकअप ले लें)।

## boot.img को मैन्युअली पैच करें {#patch-boot-image}

कुछ डिवाइस में boot.img का फ़ॉर्मैट `lz4`, `gz` और `uncompressed` जितना आम नहीं होता। इसका एक आम उदाहरण Pixel है, जिसमें boot.img `lz4_legacy` फ़ॉर्मैट में compress होता है, जबकि ramdisk `gz` में हो सकता है या वह भी `lz4_legacy` में compress हो सकता है। फ़िलहाल, अगर आप KernelSU का दिया हुआ boot.img सीधे फ़्लैश करते हैं, तो हो सकता है कि डिवाइस बूट न हो पाए। ऐसे में आप boot.img को मैन्युअली पैच करके यह काम कर सकते हैं।

Image पैच करने के लिए हमेशा `magiskboot` इस्तेमाल करने की सलाह दी जाती है; इसके दो तरीक़े हैं:

1. [magiskboot](https://github.com/topjohnwu/Magisk/releases)
2. [magiskboot_build](https://github.com/ookiineko/magiskboot_build/releases/tag/last-ci)

`magiskboot` का आधिकारिक बिल्ड सिर्फ़ Android डिवाइस पर चल सकता है; अगर आप इसे PC पर चलाना चाहते हैं, तो दूसरा विकल्प आज़मा सकते हैं।

::: tip
फ़िलहाल Android-Image-Kitchen इस्तेमाल करने की सलाह नहीं दी जाती, क्योंकि यह boot metadata (जैसे security patch level) को सही से हैंडल नहीं करता। इसलिए हो सकता है कि यह कुछ डिवाइस पर काम न करे।
:::

### तैयारी {#preparation}

1. अपने डिवाइस का stock boot.img हासिल करें। यह आपको अपने डिवाइस के निर्माता से मिल सकता है। इसके लिए आपको [payload-dumper-go](https://github.com/ssut/payload-dumper-go) की ज़रूरत पड़ सकती है।
2. KernelSU की दी हुई वह AnyKernel3 ZIP फ़ाइल डाउनलोड करें जो आपके डिवाइस के KMI वर्शन से मेल खाती हो। इसके लिए आप [custom Recovery से इंस्टॉल करें](#install-with-custom-recovery) देख सकते हैं।
3. AnyKernel3 पैकेज को unpack करें और उसमें से `Image` फ़ाइल निकालें, जो KernelSU की kernel फ़ाइल है।

### Android डिवाइस पर magiskboot का इस्तेमाल {#using-magiskboot-on-Android-devices}

1. [GitHub Releases](https://github.com/topjohnwu/Magisk/releases) से नवीनतम Magisk डाउनलोड करें।
2. `Magisk-*(version).apk` का नाम बदलकर `Magisk-*.zip` करें और उसे unzip करें।
3. ADB से `Magisk-*/lib/arm64-v8a/libmagiskboot.so` को अपने डिवाइस में push करें: `adb push Magisk-*/lib/arm64-v8a/libmagiskboot.so /data/local/tmp/magiskboot`
4. Stock boot.img और AnyKernel3 की Image को अपने डिवाइस में push करें।
5. ADB shell में जाएँ और `cd /data/local/tmp/` से उस डायरेक्टरी में जाकर `chmod +x magiskboot` चलाएँ।
6. ADB shell में जाएँ और `cd /data/local/tmp/` से उस डायरेक्टरी में जाकर `boot.img` को unpack करने के लिए `./magiskboot unpack boot.img` चलाएँ; आपको एक `kernel` फ़ाइल मिलेगी, यही आपका stock kernel है।
7. यह कमांड चलाकर `kernel` को `Image` से बदलें: `mv -f Image kernel`।
8. Boot image को repack करने के लिए `./magiskboot repack boot.img` चलाएँ; आपको एक `new-boot.img` फ़ाइल मिलेगी, इस फ़ाइल को fastboot से डिवाइस में फ़्लैश करें।

### Windows/macOS/Linux PC पर magiskboot का इस्तेमाल {#using-magiskboot-on-PC}

1. [magiskboot_build](https://github.com/ookiineko/magiskboot_build/releases/tag/last-ci) से अपने OS के लिए सही `magiskboot` binary डाउनलोड करें।
2. अपने PC पर stock `boot.img` और `Image` तैयार रखें।
3. `chmod +x magiskboot` चलाएँ।
4. संबंधित डायरेक्टरी में जाएँ और `boot.img` को unpack करने के लिए `./magiskboot unpack boot.img` चलाएँ; आपको एक `kernel` फ़ाइल मिलेगी, यही आपका stock kernel है।
5. यह कमांड चलाकर `kernel` को `Image` से बदलें: `mv -f Image kernel`।
6. Boot image को repack करने के लिए `./magiskboot repack boot.img` चलाएँ; आपको एक `new-boot.img` फ़ाइल मिलेगी, इस फ़ाइल को fastboot से डिवाइस में फ़्लैश करें।

::: info
आधिकारिक `magiskboot` `Linux` environment में सामान्य रूप से चल सकता है; अगर आप Linux यूज़र हैं, तो आधिकारिक बिल्ड इस्तेमाल कर सकते हैं।
:::

## Custom Recovery से इंस्टॉल करें {#install-with-custom-recovery}

पूर्व-शर्त: आपके डिवाइस में TWRP जैसी कोई custom Recovery होनी चाहिए। अगर आपके डिवाइस के लिए कोई custom Recovery उपलब्ध नहीं है, तो कोई दूसरा तरीक़ा अपनाएँ।

चरण:

1. [GitHub Releases](https://github.com/tiann/KernelSU/releases) से `AnyKernel3` से शुरू होने वाला वह ZIP पैकेज डाउनलोड करें जो आपके डिवाइस के वर्शन से मेल खाता हो। उदाहरण के लिए, अगर डिवाइस का kernel वर्शन `android12-5.10.66` है, तो आपको `AnyKernel3-android12-5.10.66_yyyy-MM.zip` फ़ाइल डाउनलोड करनी चाहिए (जहाँ `yyyy` साल है और `MM` महीना)।
2. डिवाइस को TWRP में रीबूट करें।
3. ADB से AnyKernel3-*.zip को डिवाइस की `/sdcard` लोकेशन में रखें और TWRP GUI में उसे इंस्टॉल करना चुनें, या इंस्टॉल करने के लिए सीधे `adb sideload AnyKernel-*.zip` चलाएँ।

नोट: अगर आप TWRP इस्तेमाल कर रहे हैं, तो यह तरीक़ा हर तरह के इंस्टॉलेशन के लिए उपयुक्त है (चाहे पहली बार इंस्टॉल करना हो या बाद का अपग्रेड)।

## दूसरे तरीक़े {#other-methods}

असल में, इन सभी इंस्टॉलेशन तरीक़ों के पीछे एक ही मूल विचार है: **मूल kernel को KernelSU के दिए हुए kernel से बदलना**; जब तक यह हो सकता है, KernelSU इंस्टॉल किया जा सकता है। दूसरे संभावित तरीक़े ये हैं:

1. पहले Magisk इंस्टॉल करें, Magisk के ज़रिए root अधिकार पाएँ, और फिर Kernel Flasher से KernelSU की AnyKernel3 ZIP फ़्लैश करें।
2. PC पर किसी भी फ़्लैशिंग टूलकिट से KernelSU का दिया हुआ kernel फ़्लैश करें।

फिर भी, अगर यह काम न करे, तो कृपया `magiskboot` वाला तरीक़ा आज़माएँ।

## इंस्टॉलेशन के बाद: मॉड्यूल सपोर्ट {#post-installation-module-support}

::: warning सिस्टम फ़ाइलों में बदलाव के लिए METAMODULE
अगर आप ऐसे मॉड्यूल इस्तेमाल करना चाहते हैं जो `/system` की फ़ाइलों में बदलाव करते हैं, तो KernelSU इंस्टॉल करने के बाद आपको एक **metamodule** इंस्टॉल करना होगा। जो मॉड्यूल सिर्फ़ स्क्रिप्ट, sepolicy या system.prop इस्तेमाल करते हैं, वे metamodule के बिना भी काम करते हैं।
:::

**`/system` में बदलाव के सपोर्ट के लिए**, कृपया [Metamodule गाइड](metamodule.md) देखें, जिससे आप:
- समझ सकें कि metamodule क्या होते हैं और इनकी ज़रूरत क्यों है
- आधिकारिक `meta-overlayfs` metamodule इंस्टॉल कर सकें
- metamodule के दूसरे विकल्पों के बारे में जान सकें
