import { defineConfig } from 'astro/config'
import tailwindcss from '@tailwindcss/vite'
import { siteFonts } from '../fonts.mts'

export default defineConfig({
    site: 'https://socials.modrex.net',
    fonts: siteFonts,
    vite: {
        plugins: [tailwindcss()],
    },
})
