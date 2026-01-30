import type { Metadata } from 'next';
import { IBM_Plex_Sans, Space_Grotesk } from 'next/font/google';
import './globals.css';
import { ThemeProvider } from '@/components/theme/ThemeProvider';
import { MetricsProvider } from '@/components/metrics/MetricsProvider';

const plex = IBM_Plex_Sans({
  subsets: ['latin'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-plex',
});

const space = Space_Grotesk({
  subsets: ['latin'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-space',
});

export const metadata: Metadata = {
  title: 'Codesearch Control',
  description: 'Local-first code indexing and semantic search dashboard.',
};

export default function RootLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  return (
    <html lang="en" suppressHydrationWarning className="dark">
      <body className={`${plex.variable} ${space.variable} font-sans antialiased`}>
        <ThemeProvider>
          <MetricsProvider>{children}</MetricsProvider>
        </ThemeProvider>
      </body>
    </html>
  );
}
