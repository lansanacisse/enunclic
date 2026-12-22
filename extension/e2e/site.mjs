/** Site d'emploi inventé, servi en HTTPS sur cette machine, avec les pièges des vrais formulaires. */
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:https';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const HOST = 'emploi.exemple.fr';
export const ATS = 'recrutement.exemple.fr';
export const HOSTS = [HOST, ATS, 'www.apec.fr', 'www.linkedin.com'];
export const PORT = 8443;
const page = (title, body) => `<!doctype html><html lang="fr"><meta charset="utf-8"><title>${title}</title>
<style>body{font:16px sans-serif;max-width:620px;margin:20px auto}label,legend{display:block;margin-top:12px}.piege{position:absolute;left:-5000px}.cache{display:none}</style>${body}</html>`;

const description = '<h2>Vos missions</h2><p>Vous pilotez le contrôle de gestion de trois sites industriels et vous encadrez une équipe de quatre personnes.</p><ul><li>Clôtures mensuelles</li><li>Budget</li></ul>';
const posting = {
  '@context': 'https://schema.org', '@type': 'JobPosting', title: 'Responsable du contrôle de gestion F/H',
  hiringOrganization: { '@type': 'Organization', name: 'Verrerie Inventée' },
  jobLocation: { address: { addressLocality: 'Lyon' } },
  description: description.replaceAll('<', '&lt;'),
};

const PAGES = {
  '/offre': page('Offre', `<script type="application/ld+json">${JSON.stringify(posting)}</script>
    <form role="search"><input name="q" placeholder="Rechercher une offre"></form>
    <h1>Responsable du contrôle de gestion F/H</h1><p>Verrerie Inventée, Lyon</p>${description}
    <a href="/postuler">Postuler</a>
    <footer><form><label>Votre e-mail <input type="email" name="newsletter"></label></form></footer>`),
  '/postuler': page('Postuler', `<h1>Votre candidature</h1>
    <form id="candidature">
      <label for="p">Prénom *</label><input id="p" name="firstName" required>
      <label for="n">Nom *</label><input id="n" name="lastName" required>
      <label for="e">E-mail *</label><input id="e" type="email" value="deja@exemple.fr">
      <label for="t">Téléphone *</label><input id="t" type="tel" required>
      <div class="piege"><label for="site">Site web</label><input id="site" name="website"></div>
      <label for="cv" style="border:1px solid;padding:6px">Joindre votre CV</label><input id="cv" class="cache" type="file" accept=".pdf">
      <label for="l">Lettre de motivation</label><textarea id="l" name="cover"></textarea>
      <div><p>Durée du préavis (en mois)</p><input id="pr" type="number"></div>
      <label for="s">Prétentions salariales (en euros)</label><input id="s" type="number">
      <label for="erp">Quel ERP maîtrisez-vous ?</label><input id="erp">
      <label for="m">Votre expérience du management</label>
      <select id="m"><option value="">Sélectionnez</option><option value="a">Équipe</option><option value="b">Projet</option></select>
      <fieldset><legend>Êtes-vous en situation de handicap ?</legend>
        <label><input type="radio" name="h" value="1"> Oui</label><label><input type="radio" name="h" value="0"> Non</label></fieldset>
      <fieldset><legend>Quels logiciels utilisez-vous ?</legend>
        <label><input type="checkbox" name="logiciels" value="1"> Power BI</label><label><input type="checkbox" name="logiciels" value="2"> Sage</label><label><input type="checkbox" name="logiciels" value="3"> SAP</label></fieldset>
      <p id="ml">Niveau d'anglais</p>
      <div id="menu" role="combobox" tabindex="0" aria-labelledby="ml" aria-expanded="false" aria-controls="liste" style="border:1px solid;padding:6px">Votre niveau</div>
      <div id="liste" role="listbox" hidden><div role="option">Courant (C1)</div><div role="option">Intermédiaire</div></div>
      <label for="lf">Lettre de motivation en PDF</label><input id="lf" type="file">
      <label><input id="ok" type="checkbox"> J'accepte la politique de confidentialité</label>
      <button>Envoyer ma candidature</button>
    </form>
    <script>
      // Comme beaucoup de sites, celui-ci ne croit que les événements : une valeur posée en silence est effacée.
      // Menu fabriqué, comme en font la plupart des bibliothèques : il s'ouvre quand on appuie.
      menu.addEventListener('mousedown', () => { liste.hidden = !liste.hidden; menu.setAttribute('aria-expanded', String(!liste.hidden)); });
      for (const o of liste.children) o.addEventListener('click', () => { menu.textContent = o.textContent; liste.hidden = true; });
      window.envois = 0; const etat = {};
      candidature.addEventListener('submit', (e) => { e.preventDefault(); window.envois++; });
      for (const c of candidature.querySelectorAll('input:not([type=file],[type=radio],[type=checkbox]), textarea')) {
        etat[c.id] = c.value;
        c.addEventListener('input', () => { etat[c.id] = c.value; });
        c.addEventListener('blur', () => { c.value = etat[c.id]; });
      }
    </script>`),
  '/integre': page('Offre et formulaire', `<script type="application/ld+json">${JSON.stringify({ ...posting, title: 'Contrôleur de gestion F/H' })}</script>
    <h1>Contrôleur de gestion F/H</h1>${description}<iframe src="https://${ATS}:${PORT}/postuler" width="600" height="500"></iframe>`),
};

export async function openSite() {
  const folder = mkdtempSync(join(tmpdir(), 'enunclic-site-'));
  const [key, cert] = [join(folder, 'cle.pem'), join(folder, 'certificat.pem')];
  execFileSync('openssl', ['req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1', '-nodes', '-days', '2',
    '-subj', `/CN=${HOST}`, '-addext', `subjectAltName=${HOSTS.map((host) => `DNS:${host}`).join(',')}`, '-keyout', key, '-out', cert], { stdio: 'ignore' });
  const server = createServer({ key: readFileSync(key), cert: readFileSync(cert) }, (request, response) => {
    const body = PAGES[new URL(request.url, 'https://x').pathname] ?? page('Offre fermée', `<h1>Offre</h1><p>${'Texte réservé au site. '.repeat(40)}</p>`);
    response.setHeader('content-type', 'text/html; charset=utf-8');
    response.end(body);
  });
  rmSync(folder, { recursive: true });
  await new Promise((done) => server.listen(PORT, '127.0.0.1', done));
  return server;
}
