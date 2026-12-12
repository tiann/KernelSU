---
description: KernelSU को बिल्ट-इन रखकर Android GKI kernel बिल्ड करने का आर्काइव किया गया संदर्भ। अब इसका रखरखाव नहीं होता; इसके बजाय Ylarod/ddk से LKM बिल्ड करें।
---

# बिल्ड कैसे करें {#how-to-build}

::: warning
यह दस्तावेज़ सिर्फ़ आर्काइव संदर्भ के लिए है और अब इसका रखरखाव नहीं किया जाता।
KernelSU v3.0 से, तेज़ iteration और बिल्ड स्पीड के लिए हमने GKI image mode का आधिकारिक सपोर्ट बंद कर दिया है। LKM बिल्ड करने के लिए `Ylarod/ddk` इस्तेमाल करने की सलाह दी जाती है।
:::

सबसे पहले, आपको kernel बिल्ड करने से जुड़ा Android का आधिकारिक दस्तावेज़ पढ़ना चाहिए:

1. [Build kernels](https://source.android.com/docs/setup/build/building-kernels)
2. [GKI release builds](https://source.android.com/docs/core/architecture/kernel/gki-release-builds)

::: warning
यह पेज GKI डिवाइस के लिए है; अगर आप पुराना kernel इस्तेमाल करते हैं, तो कृपया [non-GKI डिवाइस के लिए इंटीग्रेशन](how-to-integrate-for-non-gki) देखें।
:::

## Kernel बिल्ड करें {#build-kernel}

### Kernel का सोर्स कोड sync करें {#sync-the-kernel-source-code}

```sh
repo init -u https://android.googlesource.com/kernel/manifest
mv <kernel_manifest.xml> .repo/manifests
repo init -m manifest.xml
repo sync
```

`<kernel_manifest.xml>` फ़ाइल एक manifest है जो किसी बिल्ड की अनोखी पहचान करती है, जिससे आप उस बिल्ड को reproducible बना सकते हैं। इसके लिए आपको manifest फ़ाइल [GKI release builds](https://source.android.com/docs/core/architecture/kernel/gki-release-builds) से डाउनलोड करनी चाहिए।

### बिल्ड {#build}

कृपया पहले [Building kernels](https://source.android.com/docs/setup/build/building-kernels) देख लें।

उदाहरण के लिए, `aarch64` kernel image बिल्ड करने के लिए:

```sh
LTO=thin BUILD_CONFIG=common/build.config.gki.aarch64 build/build.sh
```

`LTO=thin` फ़्लैग जोड़ना न भूलें; वरना अगर आपके कंप्यूटर में 24 GB से कम मेमोरी है, तो बिल्ड फ़ेल हो सकता है।

Android 13 से, kernel को `bazel` से बिल्ड किया जाता है:

```sh
tools/bazel build --config=fast //common:kernel_aarch64_dist
```

::: info
कुछ Android 14 kernel में Wi-Fi/Bluetooth चलाने के लिए सभी GKI protected exports हटाने पड़ सकते हैं:

```sh
rm common/android/abi_gki_protected_exports_*
```
:::

## KernelSU के साथ kernel बिल्ड करें {#build-kernel-with-kernelsu}

अगर आप kernel को सफलतापूर्वक बिल्ड कर पा रहे हैं, तो उसमें KernelSU का सपोर्ट जोड़ना काफ़ी आसान होगा। Kernel सोर्स डायरेक्टरी के root में, नीचे दिए गए विकल्पों में से कोई एक चलाएँ:

::: code-group

```sh[नवीनतम tag (stable)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -
```

```sh[main branch (dev)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s main
```

```sh[कोई tag चुनें (जैसे v0.5.2)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.5.2
```

:::

इसके बाद kernel को दोबारा बिल्ड करें, और आपको KernelSU वाली kernel image मिल जाएगी!
