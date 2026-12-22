# Gaudio Rack Live

## ⬇️ [Télécharger pour Windows](https://github.com/Kentaya25/gaudio-rack-live/releases/download/v0.7.1/Installer-Gaudio-Rack-Live-0.7.1.exe)

Un clic sur ce lien télécharge l'installateur (version 0.7.1). Ouvre ensuite le fichier, c'est tout.
Si Windows affiche « Windows a protégé votre ordinateur » : **Informations complémentaires**,
puis **Exécuter quand même**. Le bouton vert **Code › Download ZIP** ne donne que le code
source, sans installateur.

Hôte de plugins VST3 léger pour le live et le stream, sous Windows.
Un ou plusieurs racks (une entrée → une chaîne de plugins → une ou plusieurs sorties),
vers la carte son ou vers Discord, OBS et les jeux comme un micro, avec des scènes rappelables
à la souris, au clavier (1 à 9, Espace pour GO) ou au pédalier MIDI.
Pilotes audio : **WASAPI** (toutes les cartes son) et **ASIO** (latence minimale).

![Fenêtre principale](docs/capture.png)

## Pas de son, ou les plugins n'ont pas d'effet ?

Au survol, la petite ligne en bas de la fenêtre dit à quoi sert chaque élément.

1. Clique sur **Démarrer**, puis parle ou joue dans ton micro.
2. Lis la bannière orange sous le vu-mètre ENTRÉE, si elle apparaît. Elle dit
   précisément ce qui manque : aucune entrée ouverte, rien ne vient du pilote,
   ou silence absolu. Un signal sur un autre canal n'est pas signalé : tu sais ce
   que tu as branché.
3. **Réglages audio** affiche le signal reçu sur **chaque canal** de la carte son :
   repère celui qui bouge quand tu parles.
4. Sous chaque plugin, la ligne « niveau A > B dBFS » montre le niveau à son
   entrée et à sa sortie. Si les deux bougent, le plugin traite bien le son.
   Si tu n'entends pourtant pas l'effet, tu écoutes sans doute le signal direct :
   coupe le monitoring direct de ta carte son, et écoute la sortie choisie dans
   Gaudio Rack Live.
5. Toujours bloqué : bouton **Diagnostic**, puis **Copier le diagnostic**, et
   colle le texte dans la conversation d'assistance.

En ligne de commande, `racklive.exe --list-devices` liste les pilotes et les
périphériques, avec leurs noms exacts et leurs nombres de canaux.

## Installation

1. [Télécharge l'installateur](https://github.com/Kentaya25/gaudio-rack-live/releases/download/v0.7.1/Installer-Gaudio-Rack-Live-0.7.1.exe).
   Toutes les versions sont dans les [Releases](https://github.com/Kentaya25/gaudio-rack-live/releases).
2. Double-clic. Comme l'exe n'est pas signé, Windows SmartScreen peut afficher
   « Windows a protégé votre ordinateur » : clique sur **Informations complémentaires**
   puis **Exécuter quand même**.
3. L'appli s'installe pour ton compte Windows, sans droits administrateur
   (`%LOCALAPPDATA%\Programs\Gaudio Rack Live`), avec un raccourci dans le menu Démarrer.

Pour la retirer : Paramètres Windows › Applications › Applications installées ›
**Gaudio Rack Live** › Désinstaller. Ta session et tes projets sont gardés.

Pour vérifier le fichier téléchargé : `Get-FileHash Installer-Gaudio-Rack-Live-<version>.exe`
doit donner la même empreinte SHA-256 que le fichier `.sha256` publié à côté.

Les réglages sont enregistrés dans
`%APPDATA%\Gaudio Rack Live\` (`session.json`, plus une copie de secours `session.json.bak`).

## Premier lancement

1. La fenêtre **Réglages audio** s'ouvre :
   - **Pilote** : WASAPI (fonctionne avec toutes les cartes son), ou ASIO si ta
     carte en fournit un. En ASIO, choisis ton pilote, puis coche « Utiliser les
     entrées » : un seul pilote ASIO peut être actif à la fois, donc l'entrée et
     la sortie viennent du même.
   - **Entrée** : ton interface audio. Le canal du micro se choisit ensuite dans la page
     **Routage** (un canal en mono, ou une paire en stéréo).
   - **Sortie** : ce qui part vers OBS (la sortie de ton interface).
   - **Fréquence** : « Auto » convient presque toujours (celle du périphérique, avec
     conversion si l'entrée en utilise une autre).
   - **Tampon** : 256, c'est un bon début. Monte à 512 si tu entends des craquements.
2. **Appliquer et démarrer**.
3. Gaudio Rack Live analyse tes plugins VST3 en arrière-plan, et ils apparaissent au fur
   et à mesure. Le shell Waves reste le plus long à charger la première fois. Un
   plugin qui dépasse 60 s est mis de côté, puis réessayé seul à la fin avec un
   délai plus long. Ensuite, seuls les plugins nouveaux ou modifiés sont réanalysés.

## Utilisation

- **Ajouter un plugin** : double-clic dans la liste de gauche (groupée par éditeur,
  avec une recherche).
- **Interface** : ouvre la fenêtre du plugin.
- **Actif / Bypass** : contourne le plugin sans le retirer.
- **Flèches** : changent l'ordre de la chaîne. **Croix** : retire le plugin
  (avec confirmation).
- **Couper** (en haut à droite) : coupe instantanément toute la sortie.
- Les vu-mètres affichent l'entrée et la sortie en dBFS. Le trait marque -18 dBFS.

### Plusieurs racks

- **+ Rack** ajoute un rack vide (sur la première entrée libre). Chaque rack a son nom, sa
  couleur, sa chaîne de plugins, son gain d'entrée et son volume. Clic sur un onglet : ce rack ;
  double-clic : renommer ; clic droit : couleur, dupliquer, déplacer, retirer, commandes MIDI.
- **ON** éteint le traitement (le signal passe tel quel), **COUPER** coupe le rack, **SOLO**
  ne laisse sonner que les racks en solo.
- **Routage** : pour chaque rack, une entrée (un canal en mono ou une paire en stéréo) et une ou
  plusieurs sorties. Une même entrée peut nourrir plusieurs racks ; plusieurs racks sur une même
  sortie s'additionnent.
- **Aligner les sorties** (coché par défaut) : sur une même sortie, les racks rapides sont
  retardés pour attendre le plus lent, sinon le mélange sonne « creux » (filtre en peigne). Le
  retard ajouté s'affiche dans Routage. Décoche-la si chaque rack part vers une sortie à part et
  que tu veux la latence la plus basse partout (retours de scène).
- **Vue d'ensemble** : tous les racks côte à côte, avec leurs niveaux et leurs plugins.

### Projets

- Un **projet** garde tout dans un fichier `.racklive` : racks, plugins et leurs réglages, routing,
  MIDI et scènes. Il s'enregistre tout seul, dans Documents › Gaudio Rack Live.
- Clique sur son nom en haut de la fenêtre, ou va dans la page **PROJETS** : nouveau, ouvrir,
  enregistrer sous, exporter une copie, retirer (corbeille), revenir à l'ouverture.
- La carte son reste propre à chaque ordinateur. Un plugin absent garde sa place et ses réglages.

### Scènes

- **Capturer une scène** : enregistre les réglages de tous les plugins
  ainsi que leur bypass.
- **Rappeler** : clic sur le nom, ou touches **1 à 9** du clavier.
- **GO** : **Espace**, **Page suivante** ou flèche droite passe à la scène suivante ;
  **Page précédente** ou flèche gauche revient en arrière. Une télécommande de
  présentation (qui envoie Page suivante / précédente) fait une pédale à petit prix.
  GO ne revient jamais tout seul au début de la liste.
- Clic droit sur une scène : renommer, **modifier**, apprendre une commande MIDI,
  remplacer par les réglages actuels, déplacer, supprimer.
- **Modifier une scène** : une note (pense-bête affiché en mode scène) et, pour chaque
  plugin, ce que la scène change : *réglages et bypass*, *bypass seulement* ou
  *ne pas toucher*.
- **Protéger un plugin** (clic droit sur le module) : aucune scène ne le modifie.
  Pratique pour un limiteur de sortie.
- **Rappel léger** : un plugin déjà réglé comme dans la scène n'est pas rechargé,
  seul son bypass change. Le rappel est alors instantané et inaudible.
- Double-clic sur un nom pour le renommer.

Les scènes suivent les plugins, pas leur position : tu peux réordonner la chaîne
sans casser tes scènes.

### Commandes MIDI

Choisis ton contrôleur dans **Réglages audio**, puis ouvre **Commandes MIDI** :
clique sur « Apprendre » en face d'une commande (scène suivante, précédente,
couper la sortie, une scène, le bypass d'un plugin), puis appuie sur ta pédale ou ta
touche. Une note, ou un CC à 64 et plus, déclenche la commande. Un Program Change 0
rappelle toujours la scène 1, un Program Change 1 la scène 2, et ainsi de suite.

### Mode scène

**F11** passe en plein écran pour jouer : scène en cours avec sa note, scène suivante
et gros bouton **GO**, tuiles de scènes, état de la chaîne, gros vu-mètres et
bouton **Couper la sortie**. Rien ne s'y modifie par erreur. **Échap** ou **F11** pour
revenir aux réglages.

**Verrouiller** bloque Échap, F11 et la fermeture de la fenêtre (Alt+F4, croix) pendant
le concert ; les scènes, GO et la coupure restent actifs. Pour déverrouiller,
maintiens le bouton 1,5 seconde.

### Journal

**Diagnostic › Journal** liste ce qui s'est passé depuis le lancement : scènes
rappelées (avec leur durée), coupures audio, pannes de carte, commandes MIDI.
Tout est aussi gardé dans `journal.txt`, dans le dossier des réglages. Si la séance
précédente s'est arrêtée brutalement (plantage, coupure de courant), Gaudio Rack Live
le signale au lancement suivant.

### Micro Windows pour Discord, OBS et les jeux (facultatif)

Un rack peut sortir dans une **entrée Windows** : les applis la choisissent
comme un micro et reçoivent le son traité. C'est au choix, rack par rack, en plus ou à la place des
sorties de la carte, qui ne sont pas retardées. Tant que tu ne l'actives pas, rien n'est installé dans Windows.

1. Page **Routage**, en bas : **+ Micro Windows**.
2. Choisis l'entrée : une entrée de ta carte dont tu ne te sers pas (elle prend le nom
   « Gaudio Rack Live »), ou ton seul micro s'il est unique. Dans ce cas il garde son nom, et Rack Live
   continue de recevoir le son brut.
3. Windows demande ton accord, puis son audio se coupe environ une seconde.
4. Dans Discord, choisis ce micro et coupe la suppression de bruit.

**Couper** envoie du silence. Rack Live fermé, les applis entendent le micro brut, ou rien : au choix.
**Retirer…** rend l'entrée à Windows comme avant ; la désinstallation de Rack Live le fait aussi.
Une mise à jour du pilote peut effacer le module : la page Routage le signale et propose **Réparer**.
Les applis qui ouvrent le micro en ASIO ou en mode exclusif ne passent pas par lui.

### Envoyer le son vers OBS

Dans OBS, ajoute la **sortie** choisie dans Gaudio Rack Live comme
source audio (capture de sortie audio).

## Avant un live : tester un plugin

Depuis l'invite de commandes :

```
racklive.exe --selftest "C:\Program Files\Common Files\VST3\WaveShell1-VST3 15.0_x64.vst3"
```

Chaque plugin du fichier est chargé, traite une seconde de son, et sa sauvegarde
d'état est vérifiée. Les plugins en échec sont signalés.

## Sécurités intégrées

- Le traitement audio ne fait aucune allocation de mémoire et ne prend aucun verrou.
- Un plugin qui produit des valeurs invalides (NaN) est contourné automatiquement.
  Même chose s'il renvoie des erreurs en continu : il est marqué **EN ERREUR** et
  un clic le réactive.
- La sortie est limitée à +12 dBFS au maximum pour protéger le matériel.
- Si l'interface audio est débranchée, Gaudio Rack Live réessaie de redémarrer toutes les
  3 secondes.
- La session est enregistrée automatiquement (toutes les 5 secondes en cas de
  changement, et à la fermeture).
- L'analyse des plugins se fait dans un processus séparé : un plugin qui plante
  pendant l'analyse est simplement ignoré.

## Limites à connaître

- **VST3 uniquement** : pas de VST2 ni de CLAP. Waves est en VST3, pas de souci.
- **Un plugin qui plante pendant l'utilisation fait planter Gaudio Rack Live.** Les plugins
  tournent dans le même processus que l'application, comme dans la plupart des
  hôtes. Teste-les avec `--selftest` et en conditions réelles avant un live.
- **WASAPI partagé** ajoute environ 10 à 20 ms de latence. Pour le stream, c'est
  sans importance. Pour un retour casque, utilise ASIO : en ASIO, Gaudio Rack Live
  n'ajoute aucune latence en plus de celle du pilote.
- Pas encore de MIDI vers les plugins (le MIDI sert aux
  scènes, au GO, à la coupure et aux bypass).

## Compiler soi-même (optionnel)

1. Installe Rust depuis https://rustup.rs, puis les « Build Tools for Visual Studio »
   (option C++).
2. Dans le dossier du projet :
   - version normale : `cargo build --release`
   - version ASIO (celle fournie) : installe d'abord LLVM (`winget install LLVM.LLVM`),
     puis `cargo build --release --features asio` (le SDK ASIO de Steinberg est
     téléchargé automatiquement).
3. L'exe se trouve dans `target\release\racklive.exe`.
4. Pour construire l'installateur : `powershell -File packaging\construire.ps1`,
   qui produit `dist\Installer-Gaudio-Rack-Live-<version>.exe` et son empreinte.

## Tests

`cargo test --release --workspace` lance tous les essais, sans carte son ni plugin installé
(un faux plugin VST3, qui plante sur commande, est fourni avec les essais). Notamment :
- un plugin qui plante pendant le concert, au chargement ou à la sauvegarde ;
- une carte son débranchée, une sauvegarde impossible, un fichier abîmé par une coupure de courant ;
- une longue séance simulée, sans trou ni demande de mémoire dans le son
  (`RACKLIVE_ENDURANCE_HEURES=12` pour douze heures, environ deux minutes de calcul) ;
- le routage et les formats d'échantillons ;
- les scènes, la sauvegarde et le rechargement de session ;
- la simulation des rythmes WASAPI et ASIO, avec dérive d'horloge ;
- un test d'endurance : opérations aléatoires pendant que le thread audio tourne
  (`RACKLIVE_STRESS_OPS`, `RACKLIVE_STRESS_SEED`).

## Soutenir

L'outil est gratuit et le restera. S'il te sert, tu peux soutenir son développement :
[paypal.me/GAmoureux](https://paypal.me/GAmoureux). Les retours (bugs, cartes son testées) aident tout autant :
ouvre une *issue* sur ce dépôt.

## Licence

[GPL-3.0](LICENSE) ou ultérieure. Tu peux l'utiliser librement, y compris dans ton travail. Si tu le redistribues,
modifié ou non, tu dois fournir le code source sous la même licence.

Polices Inter Tight et JetBrains Mono : licence SIL OFL 1.1 (`assets/fonts/`). La version ASIO intègre le SDK ASIO
de Steinberg, utilisé sous sa licence GPLv3. VST et ASIO sont des marques de Steinberg Media Technologies GmbH.

Un outil [Gaudio](https://gaudio.pro).
