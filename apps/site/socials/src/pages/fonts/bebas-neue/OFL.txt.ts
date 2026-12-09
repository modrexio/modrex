import license from '../../../../../public/fonts/bebas-neue/OFL.txt?raw'

export function GET(): Response {
    return new Response(license, {
        headers: { 'Content-Type': 'text/plain; charset=utf-8' },
    })
}
