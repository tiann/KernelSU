---
description: KernelSU, Android GKI डिवाइस के लिए एक ओपन-सोर्स, kernel-आधारित root समाधान है। यह kernel space से अनुमति-प्राप्त ऐप्स को root देता है और Magisk-शैली के मॉड्यूल सपोर्ट करता है।
---

# KernelSU क्या है? {#what-is-kernelsu}

KernelSU, Android GKI डिवाइस के लिए एक root समाधान है। यह kernel mode में काम करता है और userspace ऐप्स को सीधे kernel space में root अनुमति देता है।

## फ़ीचर {#features}

KernelSU की मुख्य ख़ासियत यह है कि यह **kernel-आधारित** है। KernelSU kernel mode में काम करता है, इसलिए यह ऐसा kernel इंटरफ़ेस दे सकता है जो हमारे पास पहले कभी नहीं था। उदाहरण के लिए, kernel mode में किसी भी प्रोसेस पर हार्डवेयर ब्रेकपॉइंट लगाए जा सकते हैं, किसी भी प्रोसेस की फ़िज़िकल मेमोरी को बिना नज़र में आए एक्सेस किया जा सकता है, kernel space के अंदर किसी भी system call (syscall) को इंटरसेप्ट किया जा सकता है, और ऐसी ही कई दूसरी चीज़ें की जा सकती हैं।

इसके अलावा, KernelSU एक [metamodule सिस्टम](metamodule.md) देता है, जो मॉड्यूल मैनेजमेंट के लिए एक प्लग करने योग्य आर्किटेक्चर है। पारंपरिक root समाधान माउंटिंग लॉजिक को अपने कोर में ही शामिल रखते हैं, जबकि KernelSU यह काम metamodule को सौंप देता है। इससे आप [meta-overlayfs](https://github.com/tiann/KernelSU/tree/main/userspace/meta-overlayfs) जैसे metamodule इंस्टॉल करके `/system` पार्टीशन और दूसरे पार्टीशन में systemless बदलाव कर सकते हैं।

## KernelSU का इस्तेमाल कैसे करें? {#how-to-use-kernelsu}

[इंस्टॉलेशन](installation.md) देखें।

## KernelSU को बिल्ड कैसे करें? {#how-to-build-kernelsu}

[बिल्ड कैसे करें](how-to-build.md) देखें।

## चर्चा {#discussion}

- Telegram: [@KernelSU](https://t.me/KernelSU)
