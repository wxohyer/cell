import type { Metadata } from 'next';
import './globals.css';
export const metadata: Metadata = {
  title: 'Cell · 渲染工作台交互设计',
  description: 'Cell 光追工作台第一版交互原型，基于 DropMesh 现场观察。',
};
export default function Layout({ children }: { children: React.ReactNode }) {
  return <html lang="zh-CN"><body>{children}</body></html>;
}
