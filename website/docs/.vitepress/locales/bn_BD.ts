import { createRequire } from 'module'
import { defineConfig } from 'vitepress'

const require = createRequire(import.meta.url)
const pkg = require('vitepress/package.json')

export default defineConfig({
  lang: 'bn',
  description: 'Android GKI ডিভাইসের জন্য একটি kernel-ভিত্তিক root সমাধান।',

  themeConfig: {
    nav: nav(),

    lastUpdatedText: 'সর্বশেষ আপডেট',

    sidebar: {
      '/bn_BD/guide/': sidebarGuide()
    },

    socialLinks: [
      { icon: 'github', link: 'https://github.com/tiann/KernelSU' }
    ],

    footer: {
        message: 'GPL3 লাইসেন্সের অধীনে প্রকাশিত।',
        copyright: 'Copyright © 2022-বর্তমান KernelSU ডেভেলপারগণ।'
    },

    editLink: {
        pattern: 'https://github.com/tiann/KernelSU/edit/main/website/docs/:path',
        text: 'GitHub-এ এই পেজটি এডিট করুন'
    }
  }
})

function nav() {
  return [
    { text: 'গাইড', link: '/bn_BD/guide/what-is-kernelsu' },
  ]
}

function sidebarGuide() {
  return [
    {
        text: 'গাইড',
        items: [
          { text: 'KernelSU কী?', link: '/bn_BD/guide/what-is-kernelsu' },
          { text: 'Magisk-এর সাথে পার্থক্য', link: '/bn_BD/guide/difference-with-magisk' },
          { text: 'ইনস্টলেশন', link: '/bn_BD/guide/installation' },
          { text: 'কীভাবে build করবেন', link: '/bn_BD/guide/how-to-build' },
          { text: 'non-GKI ডিভাইসে ইন্টিগ্রেট করা', link: '/bn_BD/guide/how-to-integrate-for-non-gki'},
          { text: 'আনঅফিসিয়ালি সাপোর্টেড ডিভাইস', link: '/bn_BD/guide/unofficially-support-devices.md' },
          { text: 'মডিউল গাইড', link: '/bn_BD/guide/module.md' },
          { text: 'Metamodule', link: '/bn_BD/guide/metamodule.md' },
          { text: 'মডিউল WebUI', link: '/bn_BD/guide/module-webui.md' },
          { text: 'মডিউল কনফিগারেশন', link: '/bn_BD/guide/module-config.md' },
          { text: 'One-shot script', link: '/bn_BD/guide/module-script.md' },
          { text: 'App Profile', link: '/bn_BD/guide/app-profile.md' },
          { text: 'bootloop থেকে উদ্ধার', link: '/bn_BD/guide/rescue-from-bootloop.md' },
          { text: 'x86_64 সাপোর্ট', link: '/bn_BD/guide/x86_64-support' },
          { text: 'সাধারণ জিজ্ঞাসা (FAQ)', link: '/bn_BD/guide/faq' },
          { text: 'লুকানো ফিচার', link: '/bn_BD/guide/hidden-features' },
        ]
    }
  ]
}
