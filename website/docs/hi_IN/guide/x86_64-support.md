---
description: उन x86_64 kernel पर KernelSU कैसे चलाएँ जहाँ syscall table की hardening, KernelSU के syscall hook को तोड़ देती है, और सपोर्टेड समाधानों में से किसे चुनें।
---

# x86_64 सपोर्ट {#x86-64-support}

KernelSU `x86_64` आर्किटेक्चर को पूरी तरह सपोर्ट करता है। हालाँकि, upstream kernel में हाल में हुए सुरक्षा बदलावों की वजह से, आधुनिक `x86_64` kernel पर KernelSU इंटीग्रेट करने के लिए कुछ अतिरिक्त कदम ज़रूरी हैं, ताकि हमारा unified syscall dispatcher सही ढंग से काम कर सके।

## यह क्यों टूटा? {#why-did-it-break}

Kernel के नए वर्शन में syscall table को harden करने के लिए एक [commit](https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/commit/?id=1e3ad78334a69b36e107232e337f9d693dcc9df2) लाया गया। इस बदलाव ने system call के रास्ते में मौजूद indirect branch को direct conditional branch की एक शृंखला में बदल दिया।

KernelSU का `syscall_hook` मैकेनिज़्म syscall table की एंट्री बदलने पर निर्भर करता है, ताकि इंटरसेप्ट किए गए system call हमारे unified dispatcher तक भेजे जा सकें। चूँकि नई hardening, syscall का रास्ता बदल देती है, kernel syscall table में किए गए उन बदलावों को नज़रअंदाज़ कर देता है। अगर KernelSU इस सीमा को सही ढंग से संभाले बिना लोड होने और syscall table को hook करने की कोशिश करता है, तो वह कॉल को route नहीं कर पाएगा और kernel panic से बचने के लिए इनिशियलाइज़ेशन को साफ़-सुथरे ढंग से रोक देगा।

## इसे कैसे ठीक करें? {#how-to-fix-it}

`x86_64` पर syscall hook की इस समस्या से निपटने के दो सपोर्टेड तरीके हैं:

1. Kernel का बिल्ड ऑप्शन `KSU_X86_PATCH_SYSCALL_DISPATCHER` चालू करें।
2. Kernel सोर्स के मूल पैच वाला तरीका इस्तेमाल करते रहें।

आपको इनमें से सिर्फ़ एक की ज़रूरत है। दोनों को एक साथ लागू न करें।

### विकल्प 1: `KSU_X86_PATCH_SYSCALL_DISPATCHER` चालू करें {#option-1-enable-ksu-x86-patch-syscall-dispatcher}

KernelSU 3.3.0 में `x86_64` के लिए एक आधिकारिक मैकेनिज़्म लाया गया: बिल्ड ऑप्शन `KSU_X86_PATCH_SYSCALL_DISPATCHER`।

यह ऑप्शन चालू होने पर, KernelSU रनटाइम पर harden किए गए syscall dispatcher को डायनामिक तरीके से पैच करता है, ताकि syscall hook पहले वाले kernel सोर्स पैच सेट के बिना काम कर सके। अगर आप KernelSU 3.3.0 या उससे नए वर्शन के साथ kernel बिल्ड कर रहे हैं, तो यही तरीका सुझाया जाता है।

### विकल्प 2: Kernel सोर्स के मूल पैच लागू करें {#option-2-apply-the-original-kernel-source-patches}

अगर आप `KSU_X86_PATCH_SYSCALL_DISPATCHER` चालू नहीं करना चाहते, तो आप kernel पैच वाला मूल तरीका इस्तेमाल करते रह सकते हैं।

इन नए kernel पर KernelSU को चलाने के लिए एक ऐसा पैच लागू करें जो आपको इस खास syscall hardening को बायपास करने दे।

::: danger सुरक्षा चेतावनी
इन दोनों में से कोई भी समाधान इस्तेमाल करके आप जानबूझकर उस mitigation को बायपास या कमज़ोर कर रहे हैं, जिसे speculative execution की कमज़ोरियों (vulnerabilities) से बचाने के लिए बनाया गया है।

इससे system call के लिए indirect branch का attack surface दोबारा खुल जाता है। **अगर आप कोई production सर्वर या ऐसा सिस्टम चला रहे हैं जहाँ सख्त side-channel सुरक्षा बेहद ज़रूरी है, तो इनमें से कोई भी समाधान इस्तेमाल न करें।** ये तरीके उन टेस्टिंग एनवायरनमेंट के लिए हैं जहाँ KernelSU के ज़रिए root एक्सेस को इस खास हार्डवेयर vulnerability के mitigation से ज़्यादा प्राथमिकता दी जाती है।
:::

नीचे से अपने kernel वर्शन से मेल खाने वाले पैच चुनें और लागू करें। ये पैच `X86_FEATURE_INDIRECT_SAFE` नाम का एक फ़ीचर बनाते हैं, जिसे kernel cmdline `syscall_hardening=off` से चालू किया जा सकता है।

```
For kernel 6.6:
https://github.com/android-generic/kernel_common/commit/fe9a9b4c320577c30e1f22d04039e414c6a3cdec
https://github.com/android-generic/kernel_common/commit/df772e99e392f24b395ceaf7b26974e3e4828ee9

For kernel 6.12:
https://github.com/android-generic/kernel-zenith/commit/dd2c602268fdc81f4d3b662f6a15142ac0ec7bcd
https://github.com/android-generic/kernel-zenith/commit/7d99237ae5da61c19447138da3282ae37d43857b

For kernel 6.18:
https://github.com/android-generic/kernel-zenith/commit/40b1c323d1ad29c86e041d665c7f089b9a3ccfb5
https://github.com/android-generic/kernel-zenith/commit/f5813e10b7630e1ccd86fc2c4cf30eef60b64a82
```

## मुझे कौन-सा तरीका चुनना चाहिए? {#which-method-should-i-choose}

- अगर आप KernelSU 3.3.0 या उससे नया वर्शन इस्तेमाल कर रहे हैं और KernelSU का बिल्ड कॉन्फ़िगरेशन बदल सकते हैं, तो `KSU_X86_PATCH_SYSCALL_DISPATCHER` चालू करें।
- अगर आप kernel की तरफ़ वाले अपने मौजूदा पैच वर्कफ़्लो को ही बनाए रखना चाहते हैं, तो ऊपर दिए गए मूल सोर्स पैच इस्तेमाल करते रहें।
