---
layout: home
title: होम

hero:
  name: KernelSU
  text: Android के लिए kernel-आधारित root समाधान
  tagline: ""
  image:
    src: /logo.png
    alt: KernelSU
  actions:
    - theme: brand
      text: शुरू करें
      link: /hi_IN/guide/what-is-kernelsu
    - theme: alt
      text: GitHub पर देखें
      link: https://github.com/tiann/KernelSU

features:
  - title: Kernel-आधारित
    details: जैसा कि नाम से ज़ाहिर है, KernelSU Linux kernel के अंदर चलता है, जिससे उसे userspace ऐप्स पर ज़्यादा कंट्रोल मिलता है।
  - title: Root एक्सेस कंट्रोल
    details: सिर्फ़ अनुमति-प्राप्त ऐप्स ही su को एक्सेस कर सकते हैं या देख सकते हैं; बाक़ी सभी ऐप्स को इसका पता ही नहीं चलता।
  - title: कस्टमाइज़ करने योग्य root अधिकार
    details: KernelSU में su के uid, gid, groups, capabilities और SELinux नियमों को कस्टमाइज़ किया जा सकता है, जिससे root अधिकारों को और सीमित व सुरक्षित बनाया जा सकता है।
  - title: Metamodule सिस्टम
    details: प्लग करने योग्य मॉड्यूल इन्फ़्रास्ट्रक्चर की मदद से /system में systemless बदलाव किए जा सकते हैं। मॉड्यूल माउंटिंग चालू करने के लिए meta-overlayfs जैसा कोई metamodule इंस्टॉल करें।
---
