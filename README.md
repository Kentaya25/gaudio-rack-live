# Gaudio Rack Live

**Tes plugins VST3 en direct, pour la scène et le stream.** Chaque micro ou instrument passe dans son
rack de plugins, puis ressort sur ta carte son ou, sous Windows, dans Discord et OBS. Tout se règle depuis une
console, et tes scènes s'enchaînent d'un GO.

## ⬇️ Télécharger : [Windows](https://github.com/Kentaya25/gaudio-rack-live/releases/latest/download/Gaudio-Rack-Live-Windows.exe) · [Mac](https://github.com/Kentaya25/gaudio-rack-live/releases/latest/download/Gaudio-Rack-Live-Mac.zip)

Ces liens donnent toujours la dernière version. Gratuit, code ouvert, sans compte ni publicité.
Le Mac est en **version d'essai** (puce Apple, M1 ou plus récent) : elle n'a pas encore joué avec une vraie
carte son. [Installer et ouvrir la première fois](#installer) · [Nouveautés](NOUVEAUTES.md)

![Console de Gaudio Rack Live : une tranche par rack, les sorties, le master et le bouton GO](docs/console.png)

## Ce que ça fait

- **Autant de racks que tu veux** : chacun a son entrée, ses plugins en insert, ses sorties, son fader.
- **Toutes les entrées et sorties de ta carte**, en mono ou en stéréo.
- **Des scènes** rappelées à la souris, au clavier, à la pédale MIDI ou par le bouton **GO**.
- **Des projets** : un concert entier dans un fichier, à emmener sur un autre ordinateur.
- **Une Sortie Windows** : Discord, OBS et les jeux reçoivent ton son traité comme un micro.
- **Tout s'annule** : Ctrl+Z ramène un rack, un plugin, une scène ou un câble retiré par erreur.
- **MUTE ALL sur toutes les pages**, et sur la touche **F9**.
- **Un plugin qui plante ne coupe pas le son** : il passe en bypass, le reste continue.

Pilotes : **ASIO** (latence minimale) et **WASAPI** (toutes les cartes) sous Windows, **Core Audio** sur Mac.

## Installer

### Windows

1. [Télécharge l'installateur](https://github.com/Kentaya25/gaudio-rack-live/releases/latest/download/Gaudio-Rack-Live-Windows.exe) et ouvre-le.
2. L'installateur n'est pas signé. Si « Windows a protégé votre ordinateur » s'affiche, clique sur
   **Informations complémentaires**, puis **Exécuter quand même**.

L'appli s'installe pour ton compte, sans droits administrateur, avec un raccourci dans le menu Démarrer.
Une version précédente est remplacée, tes réglages et tes scènes sont gardés. Pour la retirer :
Paramètres › Applications › Applications installées. Ta session et tes projets restent.

### Mac (version d'essai)

1. [Télécharge l'appli](https://github.com/Kentaya25/gaudio-rack-live/releases/latest/download/Gaudio-Rack-Live-Mac.zip), décompresse-la et glisse-la dans **Applications**.
2. Ouvre-la. macOS la bloque la première fois, parce qu'elle n'est pas signée par un compte Apple payant :
   va dans Réglages Système › **Confidentialité et sécurité**, puis **Ouvrir quand même**.
3. Accepte l'accès au micro (sans lui, l'entrée reste silencieuse) et au dossier Documents (tes projets).

Il faut une puce Apple (M1 ou plus récent) et macOS 11 au minimum ; elle est essayée automatiquement sur
macOS 26 et macOS 15. Tes plugins doivent exister pour puce Apple. La Sortie Windows n'existe pas sur Mac.

### Vérifier le fichier

L'empreinte SHA-256 est écrite dans la page de [chaque version](https://github.com/Kentaya25/gaudio-rack-live/releases).
Sous Windows : `Get-FileHash Gaudio-Rack-Live-Windows.exe`. Sur Mac : `shasum -a 256 Gaudio-Rack-Live-Mac.zip`.

## Premier lancement

1. La page **RÉGLAGES** s'ouvre. Choisis le pilote, l'entrée et la sortie. En ASIO, coche aussi
   « Utiliser les entrées du pilote ASIO choisi en sortie ».
2. Buffer : 256 pour commencer. Monte à 512 si tu entends des craquements.
3. **APPLIQUER ET DÉMARRER**. Parle ou joue : la page montre le signal reçu sur chaque canal de la carte.
4. Tes plugins sont analysés en arrière-plan et apparaissent au fur et à mesure. La première fois est la
   plus longue ; ensuite, seuls les nouveaux le sont.

Au survol, la ligne en bas de la fenêtre dit à quoi sert chaque élément. La partie **AIDE** des réglages
rassemble les premiers pas, tous les raccourcis et les mots du métier.

## Les pages

Le menu est à gauche ; les touches **F1** à **F7** ouvrent les sept pages, dans l'ordre. **Ctrl+Z** et **Ctrl+Y**
annulent et rétablissent, partout.

### Console (F1)

Une tranche par rack, qui se lit de haut en bas comme le son : entrée et trim, inserts, sends, sorties,
**S** et **M**, fader. À droite, une tranche par sortie de la carte et le master, avec MONO, DIM et
**MUTE ALL**. Un clic sur un plugin le choisit, son voyant fait le bypass, un double-clic ouvre sa fenêtre.
En haut : la charge et la latence de chaque rack.

### Rack (F2)

![Page Rack : les plugins du rack Voix lead, la liste des plugins et le détail du plugin choisi](docs/rack.png)

Les plugins du rack choisi, dans l'ordre du son. Double-clique un plugin dans la liste ou glisse-le à l'endroit
voulu ; la liste se range par type ou par marque. À droite, le détail du plugin choisi : son **MIX** (dry/wet),
sa latence, sa charge, et ce que les scènes ont le droit d'y changer. **SAFE** : aucune scène n'y touche,
pratique pour un limiteur de sortie.

### Scènes (F3)

![Page Scènes : le conducteur, la scène en cours, ce qui change au prochain GO et les racks](docs/scenes.png)

- **+ CAPTURER UNE SCÈNE** garde les réglages de tous les plugins de tous les racks.
- **GO**, **Espace** ou **Page suivante** : scène suivante. **Page précédente** : retour. **1** à **9** : une
  scène précise. Une télécommande de présentation fait une pédale à petit prix.
- La page montre ce qui change au prochain GO, et la note de chaque scène.
- Glisse une scène pour la déplacer. **···** ou un clic droit : renommer, modifier, commande MIDI, supprimer.
- Les scènes suivent les plugins, pas leur place : tu peux changer leur ordre sans les casser. Un plugin
  déjà réglé comme il faut n'est pas rechargé.

### Mode Jouer (F11)

![Mode Jouer : la scène en cours, la suivante, ce qui va changer et le bouton GO](docs/jouer.png)

**JOUER** passe en plein écran, lisible à deux mètres : la scène, la suivante, GO, le niveau et les mutes de
chaque rack. **Verrouiller** bloque Échap, F11 et la fermeture pendant le concert ; les
scènes, GO et MUTE ALL restent actifs. Pour déverrouiller, maintiens le bouton 1,5 seconde.

### Routing (F4)

![Page Routing : une ligne par rack, une case par entrée et par sortie](docs/routing.png)

En grille ou en câbles, au choix. Un rack écoute une entrée et sort où tu veux, avec un niveau par sortie.
Une entrée peut nourrir plusieurs racks, et plusieurs racks peuvent sortir au même endroit.

**Aligner les sorties** fait attendre les racks rapides pour que tout arrive ensemble, sans effet de peigne.
Éteins-le pour des retours de scène où chaque rack a sa propre sortie.

### MIDI (F5)

**MIDI LEARN** : l'appli passe en ambre, clique ce que tu veux piloter, touche ta pédale. C'est
assigné. Une pédale éteinte ou débranchée se voit, avec quoi faire. Plusieurs appareils à la fois, et les lettres du clavier marchent aussi. Un Program
Change 0 rappelle la scène 1, un Program Change 1 la scène 2, et ainsi de suite.

### Projets (F6)

![Panneau du projet ouvert et liste des projets](docs/projets.png)

Un projet garde tout dans un fichier `.racklive` : racks, plugins et leurs réglages, routing, MIDI, scènes.
Il s'enregistre tout seul, dans Documents › Gaudio Rack Live. Clique sur son nom en haut de la fenêtre, ou va
dans la page **PROJETS**, pour en créer un, en ouvrir un autre, l'exporter ou revenir à l'ouverture.

La carte son reste propre à chaque ordinateur. Un plugin absent garde sa place et ses réglages.

## Discord, OBS et les jeux

**Sortie Windows** (facultatif, sous Windows). Un rack sort dans une entrée Windows, que les applis choisissent
comme un micro. Ni câble virtuel, ni pilote à installer.

1. Page **ROUTING**, en bas à droite : **+ SORTIE WINDOWS**.
2. Choisis une entrée de ta carte dont tu ne te sers pas, ou ton seul micro s'il est unique : Rack Live
   continue alors de recevoir le son brut.
3. Windows demande ton accord, puis son audio se coupe environ une seconde. Ne le fais pas pendant un direct.
4. Dans Discord, choisis ce micro et coupe la suppression de bruit.

Rack Live fermé, les applis entendent le micro brut, ou du silence si tu préfères. **RETIRER…** rend l'entrée comme
avant, la désinstallation aussi. Si une mise à jour efface le module, la page propose **RÉPARER**. Les applis
qui ouvrent le micro en ASIO ou en mode exclusif ne passent pas par lui.

**OBS** peut aussi capturer directement la sortie de ta carte (capture de sortie audio).

## Pas de son, ou les plugins n'ont pas d'effet ?

1. La barre du haut est rouge ? Elle dit pourquoi rien ne sort, avec le bouton pour le régler.
2. Page **RACK** : une bannière dit ce qui manque (aucune entrée ouverte, silence sur l'entrée).
3. Page **RÉGLAGES** : repère le canal qui bouge quand tu parles, puis choisis-le comme entrée du rack.
4. Tu n'entends pas l'effet ? Tu écoutes sans doute le son direct : coupe le monitoring direct de ta carte.
5. Toujours bloqué : page **RÉGLAGES**, partie **DIAGNOSTIC**, **COPIER LE DIAGNOSTIC**, et colle-le dans une
   [*issue*](https://github.com/Kentaya25/gaudio-rack-live/issues). Relis-le avant : il contient les noms
   de ta carte et de tes plugins.

## Pensé pour ne pas te lâcher

- **Un plugin plante** : il passe aussitôt en bypass et s'affiche en rouge. **RÉESSAYER** le recharge avec ses
  derniers réglages.
- **Rack Live tombe quand même** : il se relance tout seul, recharge ta session et redémarre le son.
- **La carte est débranchée** : il attend son retour, sans basculer sur les haut-parleurs de l'ordinateur.
- **Coupure de courant, disque plein** : la session est écrite jusque sur le disque, avec une copie de
  secours.
- **Aucune demande de mémoire dans le traitement du son**, et la sortie est limitée à +12 dBFS.
- **Un journal** note les scènes, les dropouts, les pannes de carte et le plugin responsable d'un plantage.

## Limites à connaître

- **VST3 seulement** : ni VST2, ni CLAP, ni Audio Unit.
- Les plugins tournent dans Rack Live, comme dans la plupart des hôtes. Un plugin vraiment abîmé peut encore
  le faire tomber : essaie tous tes racks avant un concert.
- WASAPI ajoute environ 10 à 20 ms de latence : sans importance pour le stream. Pour un retour casque,
  utilise ASIO.
- Pas encore de MIDI vers les plugins : il pilote les scènes, les racks et les bypass.
- Rack Live est jeune et n'a servi en direct que sur une seule machine. La 0.10.0 change toute l'interface :
  essaie-la chez toi avant de la prendre sur scène. Tes retours comptent.

Pour essayer un plugin avant un live, sous Windows, dans l'invite de commandes :

```
"%LOCALAPPDATA%\Programs\Gaudio Rack Live\Gaudio Rack Live.exe" --selftest "C:\Program Files\Common Files\VST3\MonPlugin.vst3"
```

Il est chargé, traite une seconde de son, et sa sauvegarde est vérifiée. Avec `--list-devices` à la place, tu
obtiens la liste des pilotes et des cartes.

## Compiler soi-même

**Windows** : [Rust](https://rustup.rs), les « Build Tools for Visual Studio » (option C++) et LLVM
(`winget install LLVM.LLVM`).

- Appli avec ASIO : `cargo build --release --features asio` (le SDK ASIO de Steinberg est téléchargé
  automatiquement). Sans ASIO ni LLVM : `cargo build --release`.
- Installateur : `powershell -File packaging\construire.ps1`, dans `dist`.

**Mac** : Rust et les outils de ligne de commande Xcode, puis `bash packaging/mac/construire.sh`.

**Essais** : `cargo test --release --workspace`, sans carte son ni plugin installé. Un faux plugin qui plante
sur commande est fourni. Ils couvrent les plantages, la carte débranchée, les coupures de courant, les
scènes, les projets, le routing et une longue séance simulée (`RACKLIVE_ENDURANCE_HEURES=12` pour douze heures).

## Soutenir

Rack Live est gratuit et le restera. S'il te sert, tu peux soutenir son développement :
[paypal.me/GAmoureux](https://paypal.me/GAmoureux). Un retour (bug, carte son essayée) aide tout autant :
ouvre une [*issue*](https://github.com/Kentaya25/gaudio-rack-live/issues).

## Licence

[GPL-3.0](LICENSE) ou ultérieure. Tu peux l'utiliser librement, y compris dans ton travail. Si tu le
redistribues, modifié ou non, tu dois fournir le code source sous la même licence.

Polices Inter Tight et JetBrains Mono : licence SIL OFL 1.1 (`assets/fonts/`). La version ASIO intègre le SDK
ASIO de Steinberg, utilisé sous sa licence GPLv3. VST et ASIO sont des marques de Steinberg Media Technologies
GmbH. Les plugins visibles sur les captures appartiennent à leurs éditeurs et ne sont pas fournis.

Un outil [Gaudio](https://gaudio.pro).
