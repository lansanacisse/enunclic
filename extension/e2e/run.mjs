/**
 * Parcours complet dans un vrai navigateur, contre l'environnement Docker Compose local.
 * BROWSER=firefox (par défaut) ou chrome. Les captures vont dans e2e/captures.
 */
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { Builder, By, Key, until } from 'selenium-webdriver';
import * as chrome from 'selenium-webdriver/chrome.js';
import * as firefox from 'selenium-webdriver/firefox.js';
import { ATS, HOST, HOSTS, PORT, openSite } from './site.mjs';

const browser = process.env.BROWSER ?? 'firefox';
const mail = process.env.MAIL_URL ?? 'http://localhost:8025';
const root = resolve(import.meta.dirname, '..');
const captures = resolve(root, 'e2e/captures', browser);
const email = `essai-${Date.now()}@exemple.fr`;
const password = 'quatre chevaux verts';
mkdirSync(captures, { recursive: true });

async function open() {
  if (browser === 'chrome') {
    const path = resolve(root, '.output/chrome-mv3');
    const options = new chrome.Options().addArguments(
      '--no-sandbox', '--lang=fr', '--no-first-run', '--no-proxy-server', `--load-extension=${path}`,
      `--host-resolver-rules=${HOSTS.map((host) => `MAP ${host} 127.0.0.1`).join(', ')}`,
    );
    options.setAcceptInsecureCerts(true);
    if (process.env.CHROME_BINARY) options.setChromeBinaryPath(process.env.CHROME_BINARY);
    const driver = await new Builder().forBrowser('chrome').setChromeOptions(options).build();
    // Chrome tire l'identifiant d'une extension non publiée de son dossier.
    const id = createHash('sha256').update(path).digest('hex').slice(0, 32)
      .replace(/./g, (c) => String.fromCharCode(97 + parseInt(c, 16)));
    return { driver, base: `chrome-extension://${id}` };
  }
  const uuid = '3f1c9a52-6d0e-4b57-9c1e-7a2f4d8b6e10';
  const options = new firefox.Options()
    .addArguments('-headless')
    .setPreference('extensions.webextensions.uuids', JSON.stringify({ 'enunclic@lansanacisse.github.io': uuid }))
    .setPreference('network.dns.localDomains', HOSTS.join(','))
    // Accorde sans fenêtre l'accès demandé au cadre du formulaire.
    .setPreference('extensions.webextOptionalPermissionPrompts', false)
    .setPreference('network.proxy.type', 0)
    .setPreference('intl.accept_languages', 'fr');
  options.setAcceptInsecureCerts(true);
  // Donne accès aux fonctions internes, nécessaires pour ouvrir une page d'extension.
  const service = new firefox.ServiceBuilder().addArguments('--allow-system-access');
  const driver = await new Builder().forBrowser('firefox').setFirefoxOptions(options).setFirefoxService(service).build();
  const archive = readdirSync(resolve(root, '.output')).find((name) => name.endsWith('-firefox.zip'));
  await driver.installAddon(resolve(root, '.output', archive), true);
  return { driver, base: `moz-extension://${uuid}` };
}

/**
 * Clic sur l'icône d'Enunclic, qui donne accès à l'onglet affiché. Le pilote ne sait pas cliquer hors
 * de la page : on tape le raccourci clavier au niveau du système, ou on passe par l'interface de Firefox.
 */
async function clickIcon() {
  if (browser === 'chrome') {
    execFileSync('xdotool', ['key', '--clearmodifiers', 'alt+shift+e']);
  } else {
    await driver.setContext(firefox.Context.CHROME);
    await driver.findElement(By.id('enunclic_lansanacisse_github_io-BAP')).click();
    await driver.setContext(firefox.Context.CONTENT);
  }
  await driver.sleep(1000);
}

const site = await openSite();
const { driver, base } = await open();
const quote = (text) => `'${text}'`;
const wait = (locator, ms = 15_000) => driver.wait(until.elementLocated(locator), ms, `introuvable : ${locator}`);
const button = (text) => By.xpath(`//button[normalize-space()=${quote(text)}]`);
const heading = (text) => By.xpath(`//*[self::h1 or self::h2][contains(., ${quote(text)})]`);
const click = async (locator, ms) => {
  const element = await wait(locator, ms);
  await driver.wait(until.elementIsEnabled(element), 15_000);
  await driver.executeScript('arguments[0].scrollIntoView({block: "center"})', element);
  await element.click();
};
const field = async (label) => {
  const found = await wait(By.xpath(`//label[normalize-space()=${quote(label)}]`));
  return driver.findElement(By.id(await found.getAttribute('for')));
};
const fill = async (label, value) => {
  const input = await field(label);
  await input.clear();
  await input.sendKeys(value);
};
const capture = async (name) => {
  await driver.executeScript('window.scrollTo(0, 0)');
  // Toute la page, pour relire aussi ce qui dépasse.
  const height = await driver.executeScript('return document.documentElement.scrollHeight');
  await driver.manage().window().setRect({ width: 500, height: Math.min(Math.max(height + 160, 800), 3000) });
  writeFileSync(resolve(captures, `${name}.png`), await driver.takeScreenshot(), 'base64');
  await driver.manage().window().setRect({ width: 500, height: 900 });
};
/** Firefox interdit au pilote d'aller sur une page d'extension : on ouvre un onglet comme le navigateur. */
const visit = async (page) => {
  const url = `${base}/${page}`;
  if (browser === 'chrome') return driver.get(url);
  await driver.setContext(firefox.Context.CHROME);
  await driver.executeScript(
    `const triggeringPrincipal = Services.scriptSecurityManager.getSystemPrincipal();
     gBrowser.selectedTab = gBrowser.addTab(arguments[0], { triggeringPrincipal });`,
    url,
  );
  await driver.setContext(firefox.Context.CONTENT);
  await driver.wait(async () => {
    for (const handle of (await driver.getAllWindowHandles()).reverse()) {
      await driver.switchTo().window(handle);
      if ((await driver.getCurrentUrl()) === url) return true;
    }
    return false;
  }, 15_000, `page non ouverte : ${url}`);
};
const says = (text) => By.xpath(`//*[contains(@class, 'says')][contains(., ${quote(text)})]`);
const answer = async (question, text) => {
  await wait(says(question));
  const input = await wait(By.css('.ask form input, .ask form textarea'));
  await input.sendKeys(Key.chord(Key.CONTROL, 'a'));
  await input.sendKeys(text);
  await click(button('Répondre'));
};
const cvPath = resolve(root, '../crates/infra/tests/fixtures/cv-fictif.pdf');
const step = (text) => console.log(`- ${text}`);

/** L'écran entier, pour voir le vrai panneau à côté de la page. Le pilote n'y a pas accès. */
const screen = (name) => {
  if (browser === 'chrome') execFileSync('import', ['-window', 'root', resolve(captures, `${name}.png`)]);
};

async function code() {
  for (let i = 0; i < 30; i++) {
    const list = await (await fetch(`${mail}/api/v1/search?query=to:${email}`)).json();
    const id = list.messages?.[0]?.ID;
    if (id) return (await (await fetch(`${mail}/api/v1/message/${id}`)).json()).Text.match(/[A-Z2-9]{10}/)[0];
    await driver.sleep(1000);
  }
  throw new Error('aucun e-mail reçu');
}

try {
  await driver.manage().window().setRect({ width: 500, height: 900 });
  await visit('sidepanel.html');
  await wait(heading('Se connecter'));
  await capture('01-connexion');
  await fill('Adresse e-mail', 'personne@exemple.fr');
  await fill('Mot de passe', 'un mot de passe faux');
  await click(button('Se connecter'));
  await wait(By.xpath("//*[@role='alert'][contains(., 'incorrect')]"));
  step('un mauvais mot de passe est expliqué');

  await click(button('Créer un compte'));
  await fill('Adresse e-mail', email);
  await fill('Nouveau mot de passe', password);
  await click(By.css('button[type=submit]'));
  await wait(heading('Confirmer votre adresse'));
  await fill('Code reçu par e-mail', await code());
  await click(button('Confirmer'));
  await wait(heading('Qui êtes-vous'));
  step('compte créé et confirmé');

  await fill('Prénom', 'Camille');
  await fill('Nom', 'Exemple');
  await fill('Employeur actuel', 'Tissages Fictifs');
  await capture('02-identite');
  await click(button('Continuer'));
  await wait(heading('accord'));
  await capture('03-accord');
  await click(button('J’accepte'));

  await wait(heading('Votre parcours'));
  await driver.findElement(By.css('input[type=file]'))
    .sendKeys(cvPath);
  await wait(heading('Relisez votre parcours'), 60_000);
  await capture('05-relecture');
  await click(button('Tout est exact, confirmer'));
  step('CV lu, faits confirmés');

  await wait(By.css('.tabs'), 30_000);
  await wait(says('cliquez sur mon icône'));
  await capture('06-attente');
  const agent = await driver.getWindowHandle();

  // Un site qui l'interdit : rien n'est lu, l'annonce se colle.
  await driver.switchTo().newWindow('tab');
  const job = await driver.getWindowHandle();
  await driver.get(`https://www.linkedin.com:${PORT}/offre`);
  await clickIcon();
  screen('07-panneau');
  await driver.switchTo().window(agent);
  await wait(says('LinkedIn interdit les extensions'));
  await capture('07-site-ferme');
  step('LinkedIn n’est pas lu');

  // Annonce à coller, mais formulaire reconnu.
  await driver.switchTo().window(job);
  await driver.get(`https://www.apec.fr:${PORT}/postuler`);
  await clickIcon();
  await driver.switchTo().window(agent);
  await wait(says('Apec n’autorise pas la copie'));
  await wait(says('Formulaire trouvé, 15 cases'));
  if (!(await (await field('Lien de l’annonce')).getAttribute('value')).includes('apec.fr')) throw new Error('lien d’une autre page');
  await capture('07-apec');
  step('sur Apec, le formulaire est reconnu et l’annonce n’est pas lue');

  // Connexion au compte ChatGPT, sur une fausse page d'OpenAI.
  if (process.env.CHATGPT_ESSAI) {
    await click(button('Réglages'));
    await wait(heading('Votre IA'));
    await capture('07-votre-ia');
    const before = await driver.getAllWindowHandles();
    await click(button('Continuer avec ChatGPT'));
    await driver.wait(async () => (await driver.getAllWindowHandles()).length > before.length, 15_000, 'page de connexion non ouverte');
    const login = (await driver.getAllWindowHandles()).find((handle) => !before.includes(handle));
    await driver.switchTo().window(login);
    await wait(By.id('plus'));
    await driver.findElement(By.id('plus')).click();
    await wait(heading('Votre compte ChatGPT est connecté'));
    await driver.close();
    await driver.switchTo().window(agent);
    await wait(By.xpath("//*[contains(., 'camille.chatgpt@exemple.fr')]"));
    await capture('07-chatgpt-connecte');
    await click(button('Postuler'));
    step('compte ChatGPT connecté, sans mot de passe dans Enunclic');
  }

  await driver.switchTo().window(job);
  await driver.get(`https://${HOST}:${PORT}/offre?utm_source=essai`);
  await clickIcon();
  await driver.switchTo().window(agent);
  await wait(says('J’ai lu cette page'));
  const title = await field('Poste');
  if ((await title.getAttribute('value')) !== 'Responsable du contrôle de gestion F/H') throw new Error('poste mal lu');
  await capture('08-offre-lue');
  await click(button('Préparer ma candidature'));
  await wait(By.css('.letter'), 60_000);
  await wait(says('Ouvrez le formulaire'));
  await capture('09-lettre');
  step('offre lue, lettre rédigée');

  await driver.switchTo().window(job);
  await driver.findElement(By.linkText('Postuler')).click();
  await wait(By.id('candidature'));
  await clickIcon();
  await driver.switchTo().window(agent);
  await wait(says('Formulaire trouvé, 15 cases'));
  await wait(says('Téléphone'), 30_000);
  await capture('10-question');
  await answer('Téléphone', '06 12 34 56 78');
  await answer('Durée du préavis (en mois)', '2 ou 3 mois');
  await wait(By.xpath("//*[contains(., 'Un seul nombre est attendu')]"));
  await answer('Durée du préavis (en mois)', '3 mois');
  await answer('Prétentions salariales (en euros)', '62 000 €');
  await answer('Quel ERP maîtrisez-vous ?', 'Sage X3');
  await wait(says('Êtes-vous en situation de handicap'));
  await capture('11-question-privee');
  await click(button('Non'));
  await wait(says('Quels logiciels utilisez-vous'));
  await click(By.xpath("//*[contains(@class,'ask')]//label[contains(., 'Power BI')]"));
  await click(By.xpath("//*[contains(@class,'ask')]//label[contains(., 'Sage')]"));
  await capture('11-choix-multiple');
  await click(button('Répondre'));
  await wait(says('politique de confidentialité'));
  await click(button('Oui, coche-la'));
  step('questions posées une à une');

  await wait(button('Remplir la page'));
  await capture('12-pret');
  // Une consigne, comme on la donnerait à quelqu'un.
  const composer = await wait(By.css('.composer input'));
  await composer.sendKeys('Insiste sur le management', Key.ENTER);
  await wait(By.xpath("//*[@class='letter'][contains(., 'Insiste sur le management')]"), 60_000);
  step('lettre réécrite sur demande');
  await click(button('Remplir la page'));
  await wait(says('J’ai rempli 14 cases'), 30_000);
  await capture('13-rempli');

  await driver.switchTo().window(job);
  const seen = await driver.executeScript(`const v = (id) => document.getElementById(id).value;
    return { prenom: v('p'), nom: v('n'), mail: v('e'), tel: v('t'), piege: v('site'), cv: document.getElementById('cv').files[0]?.name,
      taille: document.getElementById('cv').files[0]?.size, lettre: v('l').includes('management'), preavis: v('pr'), salaire: v('s'), erp: v('erp'),
      management: v('m'), handicap: document.querySelector('[name=h]:checked')?.value, accord: document.getElementById('ok').checked, anglais: document.getElementById('menu').textContent,
      logiciels: [...document.querySelectorAll('[name=logiciels]:checked')].map((c) => c.value).join(), fichierLettre: document.getElementById('lf').files[0]?.name, envois: window.envois }`);
  const expected = { prenom: 'Camille', nom: 'Exemple', mail: 'deja@exemple.fr', tel: '06 12 34 56 78', piege: '', cv: 'CV Camille Exemple.pdf',
    taille: statSync(cvPath).size, lettre: true, preavis: '3', salaire: '62000', erp: 'Sage X3', management: 'a', handicap: '0', accord: true, anglais: 'Courant (C1)',
    logiciels: '1,2', fichierLettre: 'Lettre Camille Exemple.pdf', envois: 0 };
  for (const [key, value] of Object.entries(expected)) {
    if (seen[key] !== value) throw new Error(`page mal remplie, ${key} : ${JSON.stringify(seen[key])} au lieu de ${JSON.stringify(value)}`);
  }
  await capture('14-page-remplie');
  await driver.switchTo().window(agent);
  await click(button('M’amener au bouton d’envoi'));
  await driver.sleep(800);
  await driver.switchTo().window(job);
  if (!(await driver.executeScript("return document.querySelector('#candidature > button').style.outline !== '' && window.envois === 0"))) {
    throw new Error('bouton d’envoi non montré, ou formulaire parti tout seul');
  }
  step('page remplie comme prévu, rien d’envoyé');

  // Page rechargée : l'agent le voit au lieu de remplir au hasard.
  await driver.navigate().refresh();
  await driver.switchTo().window(agent);
  await click(button('Relire la page'));
  await wait(By.xpath("//button[normalize-space()='Remplir la page'] | //*[contains(@class, 'says')][contains(., 'cliquez sur mon icône')]"));

  await driver.switchTo().window(job);
  await clickIcon();
  await driver.switchTo().window(agent);
  await click(button('Remplir la page'));
  await wait(says('J’ai rempli'), 30_000);
  await click(button('Je l’ai envoyée'));
  await wait(says('Candidature notée comme « Envoyée »'));
  await capture('15-envoyee');
  step('candidature déclarée envoyée');

  // Le formulaire d'un logiciel de recrutement, affiché dans la page de l'entreprise.
  await driver.switchTo().window(job);
  await driver.get(`https://${HOST}:${PORT}/integre`);
  await clickIcon();
  await driver.switchTo().window(agent);
  await click(button('Nouvelle offre'));
  await click(button('Préparer ma candidature'));
  await wait(says(ATS), 60_000);
  await capture('15-cadre');
  if (browser === 'firefox') {
    await click(button('Accéder au formulaire'));
    await wait(says('Formulaire trouvé, 15 cases'));
    // Préavis, salaire et téléphone sont déjà connus.
    await wait(says('situation de handicap'), 30_000);
    step('formulaire intégré dans un cadre reconnu, réponses retenues reprises');
  }

  // La session survit à la fermeture du panneau.
  await visit('page.html');
  await click(button('Candidatures'));
  await wait(By.xpath("//*[contains(@class, 'status')][contains(., 'Envoyée')]"));
  await capture('16-candidatures');
  await click(button('Profil'));
  await wait(heading('Réponses retenues'));
  await capture('17-profil');
  await click(button('Réglages'));
  await wait(heading('Vos accords'));
  await capture('18-reglages');
  await click(button('Supprimer mon compte'));
  await fill('Confirmez avec votre mot de passe', password);
  await click(button('Supprimer définitivement'));
  await wait(heading('Se connecter'));
  step('compte supprimé, retour à la connexion');
  console.log(`Parcours complet réussi dans ${browser}`);
} catch (error) {
  await capture('echec').catch(() => {});
  screen('echec-ecran');
  console.error(await driver.executeScript(
    'return [...document.querySelectorAll("input")].map((i) => `${i.type}=${i.type === "password" ? "" : i.value}`).join(" | ")',
  ).catch(() => ''));
  console.error(await driver.findElement(By.css('body')).getText().catch(() => ''));
  throw error;
} finally {
  await driver.quit();
  site.close();
}
