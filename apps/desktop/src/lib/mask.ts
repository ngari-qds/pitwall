/**
 * An email shown without giving it away, the same way the Rust core masks it: the first two letters
 * of the name and its last, the first letter of the domain, and the top-level domain
 * (`edrinveyl@gmail.com` → `ed•••l@g•••.com`). Masking twice gives the same text.
 */
export function maskEmail(email: string): string {
  const e = email.trim();
  const part = (p: string) => {
    const c = [...p];
    if (!c.length) return '';
    if (c.length <= 2) return `${c[0]}•••`;
    if (c.length === 3) return `${c.slice(0, 2).join('')}•••`;
    return `${c.slice(0, 2).join('')}•••${c[c.length - 1]}`;
  };
  const at = e.lastIndexOf('@');
  if (at < 0) return part(e);
  const name = e.slice(0, at);
  const domain = e.slice(at + 1);
  const dot = domain.lastIndexOf('.');
  const host = dot < 0 ? domain : domain.slice(0, dot);
  const tld = dot < 0 ? '' : `.${domain.slice(dot + 1)}`;
  return `${part(name)}@${host ? `${[...host][0]}•••` : ''}${tld}`;
}
