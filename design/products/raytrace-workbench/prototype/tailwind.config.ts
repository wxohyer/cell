import type { Config } from 'tailwindcss';
export default {
  content: ['./src/**/*.{ts,tsx}'],
  theme: { extend: {
    colors: {
      brand: { DEFAULT: '#79aaff', soft: '#27384f' },
      surface: { base: '#121519', panel: '#1a1e24', raised: '#242a32', input: '#15191f' },
      txt: { DEFAULT: '#e6eaf0', muted: '#9ba5b3', dim: '#687483' },
      border: '#303741',
    },
    fontFamily: { sans: ['Inter', '-apple-system', 'BlinkMacSystemFont', 'PingFang SC', 'sans-serif'] },
    borderRadius: { control: '6px' },
  } },
  plugins: [],
} satisfies Config;
