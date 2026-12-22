/** Met une lettre en PDF, pour les sites qui la demandent en fichier. Une police standard, sans dépendance. */
import { toBase64 } from './base64';

const PAGE = { width: 595, height: 842, margin: 71, size: 11, leading: 16 };

/** Caractères propres au français que Windows-1252 range hors de Latin-1. */
const SPECIAL: Record<string, number> = { '€': 0x80, '…': 0x85, '‘': 0x91, '’': 0x92, '“': 0x93, '”': 0x94, '•': 0x95, '–': 0x96, '—': 0x97, 'Œ': 0x8c, 'œ': 0x9c, '\u202f': 0xa0 };

function encode(text: string): number[] {
  return [...text].map((c) => {
    const code = SPECIAL[c] ?? c.charCodeAt(0);
    return code < 256 && c.length === 1 ? code : 0x3f;
  });
}

const literal = (text: string) =>
  encode(text).map((code) => (code < 32 || code > 126 || code === 40 || code === 41 || code === 92 ? `\\${code.toString(8).padStart(3, '0')}` : String.fromCharCode(code))).join('');

/** Coupe les lignes. `measure` donne la largeur d'un texte, en points. */
export function wrap(text: string, width: number, measure: (text: string) => number): string[] {
  return text.split('\n').flatMap((paragraph) => {
    const lines: string[] = [];
    let line = '';
    for (const word of paragraph.split(/ +/)) {
      const longer = line ? `${line} ${word}` : word;
      if (line && measure(longer) > width) {
        lines.push(line);
        line = word;
      } else line = longer;
    }
    return [...lines, line];
  });
}

export function letterPdf(letter: string, measure: (text: string) => number): string {
  const { width, height, margin, size, leading } = PAGE;
  const lines = wrap(letter, width - 2 * margin, measure);
  const perPage = Math.floor((height - 2 * margin) / leading);
  const pages: string[][] = [];
  for (let i = 0; i < lines.length; i += perPage) pages.push(lines.slice(i, i + perPage));
  const kids = pages.map((_, i) => `${4 + i * 2} 0 R`).join(' ');
  const objects = [
    '<< /Type /Catalog /Pages 2 0 R >>',
    `<< /Type /Pages /Count ${pages.length} /Kids [${kids}] >>`,
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
    ...pages.flatMap((page, i) => {
      const stream = `BT /F1 ${size} Tf ${leading} TL ${margin} ${height - margin} Td ${page.map((l) => `(${literal(l)}) Tj T*`).join(' ')} ET`;
      return [
        `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${width} ${height}] /Resources << /Font << /F1 3 0 R >> >> /Contents ${5 + i * 2} 0 R >>`,
        `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`,
      ];
    }),
  ];
  let body = '%PDF-1.4\n';
  const offsets = objects.map((object, i) => {
    const at = body.length;
    body += `${i + 1} 0 obj\n${object}\nendobj\n`;
    return at;
  });
  const start = body.length;
  body += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((at) => `${String(at).padStart(10, '0')} 00000 n \n`).join('')}`;
  body += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${start}\n%%EOF\n`;
  // Tout est en ASCII : un caractère vaut un octet, les positions sont justes.
  return toBase64(new TextEncoder().encode(body));
}

/** Largeur mesurée par le navigateur. Arial a les mêmes largeurs qu'Helvetica. */
export function measureWith(canvas: HTMLCanvasElement): (text: string) => number {
  const context = canvas.getContext('2d');
  if (!context) return (text) => text.length * PAGE.size * 0.55;
  context.font = `${PAGE.size}px Helvetica, Arial, "Liberation Sans", sans-serif`;
  return (text) => context.measureText(text).width * 1.02;
}
