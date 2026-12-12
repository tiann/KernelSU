---
description: डिवाइस सपोर्ट, bootloader अनलॉक करने, मॉड्यूल, Zygisk और Xposed, Magisk के साथ कम्पैटिबिलिटी और पुराने kernel से जुड़े KernelSU के आम सवालों के जवाब।
---

# अक्सर पूछे जाने वाले सवाल (FAQ) {#faq}

## क्या KernelSU मेरे डिवाइस को सपोर्ट करता है? {#does-kernelsu-support-my-device}

KernelSU उन Android डिवाइस को सपोर्ट करता है जिनका bootloader अनलॉक है। हालाँकि, आधिकारिक सपोर्ट सिर्फ़ GKI Linux Kernel 5.10+ के लिए है (व्यवहार में इसका मतलब है कि सपोर्ट पाने के लिए आपका डिवाइस Android 12 के साथ लॉन्च हुआ होना चाहिए)।

आप KernelSU मैनेजर के ज़रिए आसानी से जाँच सकते हैं कि आपका डिवाइस सपोर्टेड है या नहीं। मैनेजर [यहाँ](https://github.com/tiann/KernelSU/releases) उपलब्ध है।

अगर ऐप `Not installed` दिखाता है, तो इसका मतलब है कि आपका डिवाइस KernelSU द्वारा आधिकारिक रूप से सपोर्टेड है।

अगर ऐप `Unsupported` दिखाता है, तो इसका मतलब है कि आपका डिवाइस फ़िलहाल आधिकारिक रूप से सपोर्टेड नहीं है। हालाँकि, आप kernel का सोर्स कोड बिल्ड करके उसमें KernelSU इंटीग्रेट कर सकते हैं, या [अनौपचारिक रूप से सपोर्टेड डिवाइस](unofficially-support-devices) देख सकते हैं।

## क्या KernelSU इस्तेमाल करने के लिए bootloader अनलॉक करना ज़रूरी है? {#do-i-need-to-unlock-the-bootloader-to-use-kernelsu}

हाँ। KernelSU के लिए अनलॉक किया हुआ bootloader ज़रूरी है।

## क्या KernelSU मॉड्यूल सपोर्ट करता है? {#does-kernelsu-support-modules}

हाँ, ज़्यादातर Magisk मॉड्यूल KernelSU पर काम करते हैं। हालाँकि, अगर आपके मॉड्यूल को `/system` की फ़ाइलों में बदलाव करना है, तो आपको एक [metamodule](metamodule.md) (जैसे `meta-overlayfs`) इंस्टॉल करना होगा। मॉड्यूल के बाकी फ़ीचर metamodule के बिना भी काम करते हैं। ज़्यादा जानकारी के लिए [मॉड्यूल गाइड](module.md) देखें।

## क्या KernelSU Xposed सपोर्ट करता है? {#does-kernelsu-support-xposed}

हाँ, आप [ZygiskNext](https://github.com/Dr-TSNG/ZygiskNext) के साथ LSPosed (या Xposed पर आधारित कोई दूसरा आधुनिक प्रोजेक्ट) इस्तेमाल कर सकते हैं।

## क्या KernelSU Zygisk सपोर्ट करता है? {#does-kernelsu-support-zygisk}

KernelSU में Zygisk का बिल्ट-इन सपोर्ट नहीं है, लेकिन इसके लिए आप [ZygiskNext](https://github.com/Dr-TSNG/ZygiskNext) जैसा कोई मॉड्यूल इस्तेमाल कर सकते हैं।

## क्या KernelSU, Magisk के साथ कम्पैटिबल है? {#is-kernelsu-compatible-with-magisk}

KernelSU का मॉड्यूल सिस्टम Magisk के magic mount से टकराता है। अगर KernelSU में कोई भी मॉड्यूल चालू है, तो Magisk पूरी तरह काम करना बंद कर देगा।

हालाँकि, अगर आप KernelSU का सिर्फ़ `su` इस्तेमाल करते हैं, तो वह Magisk के साथ ठीक से काम करेगा। KernelSU `kernel` में बदलाव करता है, जबकि Magisk `ramdisk` में, इसलिए दोनों साथ-साथ काम कर सकते हैं।

## क्या KernelSU, Magisk की जगह ले लेगा? {#will-kernelsu-substitute-magisk}

नहीं। Magisk की जगह लेना हमारा लक्ष्य नहीं है। Magisk पहले से ही एक बेहतरीन यूज़रस्पेस root समाधान है। KernelSU का ध्यान Magisk को हटाने पर नहीं, बल्कि यूज़र को kernel के इंटरफ़ेस उपलब्ध कराने पर है।

## क्या KernelSU non-GKI डिवाइस को सपोर्ट कर सकता है? {#can-kernelsu-support-non-gki-devices}

यह संभव है। लेकिन आपको kernel का सोर्स डाउनलोड करना होगा, KernelSU को source tree में इंटीग्रेट करना होगा और kernel खुद compile करना होगा।

## क्या KernelSU, Android 12 से नीचे के डिवाइस को सपोर्ट कर सकता है? {#can-kernelsu-support-devices-below-android-12}

KernelSU की कम्पैटिबिलिटी डिवाइस के kernel पर निर्भर करती है, और इसका Android वर्शन से कोई लेना-देना नहीं है। पाबंदी बस इतनी है कि Android 12 के साथ लॉन्च हुए डिवाइस का kernel वर्शन 5.10+ होना चाहिए (GKI डिवाइस)। इसलिए:

1. Android 12 के साथ लॉन्च हुए डिवाइस ज़रूर सपोर्टेड होंगे।
2. पुराने kernel वाले डिवाइस (Android 12 वाले कुछ डिवाइस में भी पुराना kernel होता है) कम्पैटिबल हैं (आपको kernel खुद बिल्ड करना होगा)।

## क्या KernelSU पुराने kernel को सपोर्ट कर सकता है? {#can-kernelsu-support-old-kernel}

यह संभव है। KernelSU को अब kernel 4.14 तक backport किया जा चुका है। उससे पुराने kernel के लिए आपको इसे मैन्युअल तरीके से backport करना होगा, और PR का हमेशा स्वागत है!

## पुराने kernel के लिए KernelSU कैसे इंटीग्रेट करें? {#how-to-integrate-kernelsu-for-an-older-kernel}

कृपया [non-GKI डिवाइस के लिए इंटीग्रेट करना](how-to-integrate-for-non-gki) गाइड देखें।

## मेरा Android वर्शन 13 है, तो kernel "android12-5.10" क्यों दिखाता है? {#why-my-android-version-is-13-and-the-kernel-shows-android12-5-10}

Kernel वर्शन का Android वर्शन से कोई लेना-देना नहीं है। अगर आपको kernel फ़्लैश करना है, तो हमेशा kernel वर्शन को देखें; Android वर्शन उतना अहम नहीं है।

## मेरा डिवाइस GKI 1.0 है, क्या मैं इसे इस्तेमाल कर सकता हूँ? {#i-m-gki-1-0-can-i-use-this}

GKI 1.0, GKI 2.0 से बिल्कुल अलग है; आपको kernel खुद compile करना होगा।

## मैं `/system` को RW कैसे बनाऊँ? {#how-can-i-make-system-rw}

हम सिस्टम पार्टिशन में सीधे बदलाव करने की सलाह नहीं देते। इसे systemless तरीके से बदलने के लिए कृपया [मॉड्यूल गाइड](module.md) देखें। अगर आप फिर भी ऐसा करना ही चाहते हैं, तो [magisk_overlayfs](https://github.com/HuskyDG/magic_overlayfs) देखें।

## क्या KernelSU hosts में बदलाव कर सकता है? मैं AdAway कैसे इस्तेमाल करूँ? {#can-kernelsu-modify-hosts-how-can-i-use-adaway}

बिल्कुल। लेकिन KernelSU में hosts का बिल्ट-इन सपोर्ट नहीं है; इसके लिए आप [systemless-hosts](https://github.com/symbuzzer/systemless-hosts-KernelSU-module) जैसा कोई मॉड्यूल इंस्टॉल कर सकते हैं।

## नए इंस्टॉलेशन के बाद मेरे मॉड्यूल काम क्यों नहीं कर रहे? {#why-aren-t-my-modules-working-after-fresh-install}

अगर आपके मॉड्यूल को `/system` की फ़ाइलों में बदलाव करना है, तो `system` डायरेक्टरी को माउंट करने के लिए आपको एक [metamodule](metamodule.md) इंस्टॉल करना होगा। मॉड्यूल के बाकी फ़ीचर (स्क्रिप्ट, sepolicy, system.prop) metamodule के बिना भी काम करते हैं।

**समाधान**: इंस्टॉलेशन के निर्देशों के लिए [Metamodule गाइड](metamodule.md) देखें।

## Metamodule क्या है और मुझे इसकी ज़रूरत क्यों है? {#what-is-a-metamodule-and-why-do-i-need-one}

Metamodule एक खास मॉड्यूल है जो सामान्य मॉड्यूल को माउंट करने के लिए इंफ़्रास्ट्रक्चर देता है। पूरी जानकारी के लिए [Metamodule गाइड](metamodule.md) देखें।
