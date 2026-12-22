/**
 * Parcours complet dans un vrai navigateur, contre l'environnement Docker Compose local.
 * BROWSER=firefox (par défaut) ou chrome. Les captures vont dans e2e/captures.
 */
import { createHash } from 'node:crypto';
import { mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { Builder, By, Key, until } from 'selenium-webdriver';
import * as chrome from 'selenium-webdriver/chrome.js';
import * as firefox from 'selenium-webdriver/firefox.js';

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
      '--headless=new', '--no-sandbox', '--lang=fr', `--load-extension=${path}`,
    );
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
    .setPreference('extensions.webextensions.uuids', JSON.stringify({ 'jobless@lansanacisse.github.io': uuid }))
    .setPreference('intl.accept_languages', 'fr');
  // Donne accès aux fonctions internes, nécessaires pour ouvrir une page d'extension.
  const service = new firefox.ServiceBuilder().addArguments('--allow-system-access');
  const driver = await new Builder().forBrowser('firefox').setFirefoxOptions(options).setFirefoxService(service).build();
  const archive = readdirSync(resolve(root, '.output')).find((name) => name.endsWith('-firefox.zip'));
  await driver.installAddon(resolve(root, '.output', archive), true);
  return { driver, base: `moz-extension://${uuid}` };
}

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
const step = (text) => console.log(`- ${text}`);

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

  await wait(heading('Que cherchez-vous'));
  await (await field('Métier recherché')).sendKeys('Contrôleur de gestion', Key.ENTER);
  await fill('Lieu', 'Lyon');
  const suggestion = By.xpath("//ul[@class='suggestions']//button[contains(., 'Lyon')][contains(., '69')]");
  // L'annuaire des communes est un service public : s'il est en panne, l'extension doit le dire et laisser continuer.
  const outage = By.xpath("//*[contains(., 'La recherche de communes ne répond pas')]");
  await driver.wait(async () => (await driver.findElements(suggestion)).length || (await driver.findElements(outage)).length, 30_000,
    'ni commune proposée, ni panne annoncée');
  if ((await driver.findElements(suggestion)).length) {
    await click(suggestion);
    step('commune trouvée');
  } else step('annuaire des communes injoignable, panne annoncée, parcours poursuivi sans lieu');
  await fill('Salaire minimum, brut annuel en euros', '58 000');
  await capture('04-recherche');
  await click(button('Continuer'));

  await wait(heading('Votre parcours'));
  await driver.findElement(By.css('input[type=file]'))
    .sendKeys(resolve(root, '../crates/infra/tests/fixtures/cv-fictif.pdf'));
  await wait(heading('Relisez votre parcours'), 60_000);
  await capture('05-relecture');
  await click(button('Tout est exact, confirmer'));
  step('CV lu, faits confirmés');

  await wait(By.css('.tabs'), 30_000);
  await capture('06-attente');
  await wait(By.css('.offer'), 300_000);
  await wait(heading(new Date().toLocaleDateString('fr-FR', { month: 'long', timeZone: 'Europe/Paris' })));
  await capture('07-offres');
  const before = (await driver.findElements(By.css('.offer'))).length;
  await click(By.xpath("(//button[normalize-space()='Écarter'])[last()]"));
  await driver.wait(async () => (await driver.findElements(By.css('.offer'))).length === before - 1, 10_000);
  step(`${before} offres proposées, une écartée`);

  await click(button('Préparer ma candidature'));
  await wait(button('Approuver cette lettre'), 60_000);
  await capture('08-lettre');
  await click(button('Modifier'));
  const letter = await wait(By.id('lettre'));
  await driver.executeScript(`window.trace = [];
    for (const type of ['keydown', 'input', 'submit'])
      document.addEventListener(type, (e) => window.trace.push(type + ':' + (e.key ?? '') + ':' + (e.ctrlKey ?? '') + ':' + document.getElementById('lettre')?.value.length), true);`);
  await letter.sendKeys(Key.chord(Key.CONTROL, Key.END), ' (relue)');
  step(`saisie : ${JSON.stringify(await letter.getProperty('value')).slice(-60)} ${await driver.executeScript('return window.trace.join(" ")')}`);
  await click(button('Enregistrer'));
  await wait(By.xpath("//*[@class='letter'][contains(., '(relue)')]"));
  await click(button('Approuver cette lettre'));
  await wait(button('Copier la lettre'));
  await capture('09-approuvee');
  await click(button('Je l’ai envoyée'));
  await wait(heading('Et ensuite'));
  // Une date se saisit différemment selon la langue du navigateur : on la pose directement.
  await driver.executeScript(
    "arguments[0].value = '2030-01-15'; arguments[0].dispatchEvent(new Event('input', { bubbles: true }))",
    await field('Me relancer le'),
  );
  await click(button('Prévoir la relance'));
  await wait(By.xpath("//*[contains(., 'Relance prévue le 15 janvier')]"));
  await capture('10-envoyee');
  step('lettre modifiée, approuvée, déclarée envoyée');

  // La session survit à la fermeture du panneau.
  await visit('page.html');
  await click(button('Candidatures'));
  await wait(By.xpath("//*[contains(@class, 'status')][contains(., 'Envoyée')]"));
  await capture('11-candidatures');
  await click(button('Profil'));
  await wait(heading('Parcours'));
  await capture('12-profil');
  await click(button('Réglages'));
  await wait(heading('Vos accords'));
  await capture('13-reglages');
  await click(button('Supprimer mon compte'));
  await fill('Confirmez avec votre mot de passe', password);
  await click(button('Supprimer définitivement'));
  await wait(heading('Se connecter'));
  step('compte supprimé, retour à la connexion');
  console.log(`Parcours complet réussi dans ${browser}`);
} catch (error) {
  await capture('echec').catch(() => {});
  console.error(await driver.executeScript(
    'return [...document.querySelectorAll("input")].map((i) => `${i.type}=${i.type === "password" ? "" : i.value}`).join(" | ")',
  ).catch(() => ''));
  console.error(await driver.findElement(By.css('body')).getText().catch(() => ''));
  throw error;
} finally {
  await driver.quit();
}
