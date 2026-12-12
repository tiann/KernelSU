---
description: KernelSU built-in অবস্থায় Android GKI kernel build করার আর্কাইভ করা রেফারেন্স। এটি আর রক্ষণাবেক্ষণ করা হয় না; এর বদলে Ylarod/ddk দিয়ে LKM build করুন।
---

# কীভাবে build করবেন {#how-to-build}

::: warning
এই ডকুমেন্টটি শুধু আর্কাইভ রেফারেন্স হিসেবে রাখা হয়েছে এবং এটি আর রক্ষণাবেক্ষণ করা হয় না।
দ্রুত iteration ও build speed-এর জন্য KernelSU v3.0 থেকে আমরা GKI image mode-এর অফিসিয়াল সাপোর্ট বাদ দিয়েছি। LKM build করার জন্য `Ylarod/ddk` ব্যবহার করার পরামর্শ দেওয়া হচ্ছে।
:::

প্রথমে kernel build করা নিয়ে Android-এর অফিসিয়াল ডকুমেন্টেশন পড়ে নিন:

1. [Build kernels](https://source.android.com/docs/setup/build/building-kernels)
2. [GKI release builds](https://source.android.com/docs/core/architecture/kernel/gki-release-builds)

::: warning
এই পেজটি GKI ডিভাইসের জন্য; আপনি পুরোনো kernel ব্যবহার করলে [non-GKI ডিভাইসে ইন্টিগ্রেট করা](how-to-integrate-for-non-gki) দেখুন।
:::

## Kernel build করা {#build-kernel}

### Kernel source code sync করা {#sync-the-kernel-source-code}

```sh
repo init -u https://android.googlesource.com/kernel/manifest
mv <kernel_manifest.xml> .repo/manifests
repo init -m manifest.xml
repo sync
```

`<kernel_manifest.xml>` ফাইলটি এমন একটি manifest যা একটি build-কে অনন্যভাবে চিহ্নিত করে, ফলে build-টি reproducible করা যায়। এ জন্য [GKI release builds](https://source.android.com/docs/core/architecture/kernel/gki-release-builds) থেকে manifest ফাইলটি ডাউনলোড করে নিতে হবে।

### Build {#build}

আগে [Building kernels](https://source.android.com/docs/setup/build/building-kernels) দেখে নিন।

উদাহরণস্বরূপ, একটি `aarch64` kernel image build করতে:

```sh
LTO=thin BUILD_CONFIG=common/build.config.gki.aarch64 build/build.sh
```

`LTO=thin` flag যোগ করতে ভুলবেন না; নইলে আপনার কম্পিউটারের memory 24 GB-এর কম হলে build ব্যর্থ হতে পারে।

Android 13 থেকে kernel build করা হয় `bazel` দিয়ে:

```sh
tools/bazel build --config=fast //common:kernel_aarch64_dist
```

::: info
কিছু Android 14 kernel-এ Wi-Fi/Bluetooth সচল রাখতে সব GKI protected export মুছে ফেলার প্রয়োজন হতে পারে:

```sh
rm common/android/abi_gki_protected_exports_*
```
:::

## KernelSU সহ kernel build করা {#build-kernel-with-kernelsu}

Kernel সফলভাবে build করতে পারলে KernelSU-এর সাপোর্ট যোগ করা তুলনামূলকভাবে সহজ। Kernel source ডিরেক্টরির root-এ নিচের যেকোনো একটি অপশন চালান:

::: code-group

```sh[সর্বশেষ tag (stable)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -
```

```sh[main branch (dev)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s main
```

```sh[নির্দিষ্ট tag (যেমন v0.5.2)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.5.2
```

:::

এরপর kernel আবার build করুন, তাহলেই KernelSU সহ একটি kernel image পেয়ে যাবেন!
