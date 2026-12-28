<div dir="rtl">

‏[English](README.md) | [Español](README_ES.md) | [简体中文](README_CN.md) | [繁體中文](README_TW.md) | [日本語](README_JP.md) | [한국어](README_KR.md) | [Polski](README_PL.md) | [Português (Brasil)](README_PT-BR.md) | [Türkçe](README_TR.md) | [Русский](README_RU.md) | [Tiếng Việt](README_VI.md) | [Indonesia](README_ID.md) | [עברית](README_IW.md) | [हिंदी](README_IN.md) | [Italiano](README_IT.md) | **العربية**

# KernelSU

<img src="https://kernelsu.org/logo.png" style="width: 96px;" alt="الشعار">

حل للحصول على صلاحيات الجذر (root) على أجهزة أندرويد، يعمل على مستوى النواة (kernel).

[![Latest release](https://img.shields.io/github/v/release/tiann/KernelSU?label=Release&logo=github)](https://github.com/tiann/KernelSU/releases/latest)
[![Weblate](https://img.shields.io/badge/Localization-Weblate-teal?logo=weblate)](https://hosted.weblate.org/engage/kernelsu)
[![Channel](https://img.shields.io/badge/Follow-Telegram-blue.svg?logo=telegram)](https://t.me/KernelSU)
[![License: GPL v2](https://img.shields.io/badge/License-GPL%20v2-orange.svg?logo=gnu)](https://www.gnu.org/licenses/old-licenses/gpl-2.0.en.html)
[![GitHub License](https://img.shields.io/github/license/tiann/KernelSU?logo=gnu)](/LICENSE)

## الميزات

1. إدارة `su` وصلاحيات الجذر على مستوى النواة.
2. نظام إضافات قائم على [الإضافات الفوقية (metamodules)](https://kernelsu.org/guide/metamodule.html): بنية تحتية قابلة للتركيب والاستبدال لإجراء تعديلات على النظام دون المساس بأقسامه (systemless).
3. [ملف تعريف التطبيق (App Profile)](https://kernelsu.org/guide/app-profile.html): احبس صلاحيات الجذر داخل قفص.

## حالة التوافق

يدعم KernelSU رسميًا أجهزة أندرويد التي تعمل بنواة GKI 2.0 (النواة 5.10 وما بعدها). كما يدعم النوى الأقدم (4.14 وما بعدها)، لكن يلزم بناء النواة يدويًا.

وبذلك يدعم KernelSU كلًا من WSA و ChromeOS وأندرويد القائم على الحاويات.

يدعم KernelSU حاليًا المعماريتين `arm64-v8a` و `x86_64`.

> ⚠️ **تحذير:** أدخلت إصدارات النواة الحديثة تغييرًا كاسرًا للتوافق يتسبب في تعطل KernelSU وقد يؤدي إلى انهيار النواة (kernel panic) على معمارية `x86_64`! راجع الموقع الرسمي لمزيد من المعلومات!

## الاستخدام

- [التثبيت](https://kernelsu.org/guide/installation.html)
- [طريقة البناء](https://kernelsu.org/guide/how-to-build.html)
- [الموقع الرسمي](https://kernelsu.org/)

## الترجمة

لم نعد نقبل المساهمات في ترجمة KernelSU عبر Weblate. تُنجز جميع الترجمات الآن باستخدام النماذج اللغوية الكبيرة (LLMs).

إذا أردت إضافة دعم للغة جديدة، فلا تتردد في فتح طلب سحب (PR). يرجى العلم أن التعديلات على الترجمات الإنجليزية والصينية الحالية غير مقبولة.

## النقاش

- ‏Telegram: [@KernelSU](https://t.me/KernelSU)

## الأمان

للاطلاع على كيفية الإبلاغ عن الثغرات الأمنية في KernelSU، راجع [SECURITY.md](/SECURITY.md).

## الترخيص

- الملفات الموجودة في المجلدين `kernel` و `uapi` مرخصة بموجب [GPL-2.0-only](https://www.gnu.org/licenses/old-licenses/gpl-2.0.en.html). وتحمل ملفات الترويسة (headers) في `uapi` أيضًا [Linux-syscall-note](https://spdx.org/licenses/Linux-syscall-note.html)، لذا يجوز لبرامج فضاء المستخدم (userspace) تضمينها.
- جميع الأجزاء الأخرى باستثناء المجلدين `kernel` و `uapi` مرخصة بموجب [GPL-3.0-or-later](https://www.gnu.org/licenses/gpl-3.0.html).

## الشكر والتقدير

- ‏[Kernel-Assisted Superuser](https://git.zx2c4.com/kernel-assisted-superuser/about/): فكرة KernelSU.
- ‏[Magisk](https://github.com/topjohnwu/Magisk): أداة الجذر القوية.
- ‏[genuine](https://github.com/brevent/genuine/): التحقق من توقيع APK v2.
- ‏[Diamorphine](https://github.com/m0nad/Diamorphine): بعض تقنيات rootkit.

</div>
