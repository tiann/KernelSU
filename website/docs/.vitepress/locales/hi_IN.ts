import { createRequire } from 'module'
import { defineConfig } from 'vitepress'

const require = createRequire(import.meta.url)
const pkg = require('vitepress/package.json')

export default defineConfig({
  lang: 'hi',
  description: 'Android GKI डिवाइस के लिए kernel-आधारित root समाधान।',

  themeConfig: {
    nav: nav(),

    lastUpdatedText: 'आख़िरी अपडेट',

    sidebar: {
      '/hi_IN/guide/': sidebarGuide()
    },

    socialLinks: [
      { icon: 'github', link: 'https://github.com/tiann/KernelSU' }
    ],

    footer: {
        message: 'GPL3 लाइसेंस के तहत जारी।',
        copyright: 'Copyright © 2022-वर्तमान KernelSU डेवलपर्स।'
    },

    editLink: {
        pattern: 'https://github.com/tiann/KernelSU/edit/main/website/docs/:path',
        text: 'इस पेज को GitHub पर एडिट करें'
    }
  }
})

function nav() {
  return [
    { text: 'गाइड', link: '/hi_IN/guide/what-is-kernelsu' },
  ]
}

function sidebarGuide() {
  return [
    {
        text: 'गाइड',
        items: [
          { text: 'KernelSU क्या है?', link: '/hi_IN/guide/what-is-kernelsu' },
          { text: 'Magisk से अंतर', link: '/hi_IN/guide/difference-with-magisk' },
          { text: 'इंस्टॉलेशन', link: '/hi_IN/guide/installation' },
          { text: 'बिल्ड कैसे करें', link: '/hi_IN/guide/how-to-build' },
          { text: 'non-GKI डिवाइस के लिए इंटीग्रेशन', link: '/hi_IN/guide/how-to-integrate-for-non-gki'},
          { text: 'अनौपचारिक रूप से सपोर्टेड डिवाइस', link: '/hi_IN/guide/unofficially-support-devices.md' },
          { text: 'मॉड्यूल गाइड', link: '/hi_IN/guide/module.md' },
          { text: 'Metamodule', link: '/hi_IN/guide/metamodule.md' },
          { text: 'मॉड्यूल WebUI', link: '/hi_IN/guide/module-webui.md' },
          { text: 'मॉड्यूल कॉन्फ़िगरेशन', link: '/hi_IN/guide/module-config.md' },
          { text: 'One-shot script', link: '/hi_IN/guide/module-script.md' },
          { text: 'App Profile', link: '/hi_IN/guide/app-profile.md' },
          { text: 'bootloop से बचाव', link: '/hi_IN/guide/rescue-from-bootloop.md' },
          { text: 'x86_64 सपोर्ट', link: '/hi_IN/guide/x86_64-support' },
          { text: 'अक्सर पूछे जाने वाले सवाल', link: '/hi_IN/guide/faq' },
          { text: 'छिपे हुए फ़ीचर', link: '/hi_IN/guide/hidden-features' },
        ]
    }
  ]
}
