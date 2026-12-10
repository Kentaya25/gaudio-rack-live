# RackLive

Hôte de plugins VST3 léger pour le live et le stream, sous Windows.
Une entrée → une chaîne de plugins → une sortie, avec des snapshots rappelables
à la souris, au clavier (1 à 9) ou en MIDI (Program Change).
Pilotes audio : **WASAPI** (toutes les cartes son) et **ASIO** (latence minimale).

## Pas de son, ou les plugins n'ont pas d'effet ?

1. Clique sur **Démarrer**, puis parle ou joue dans ton micro.
2. Lis la bannière orange sous le vu-mètre ENTRÉE, si elle apparaît. Elle dit
   précisément ce qui manque : aucune entrée ouverte, rien ne vient du pilote,
   silence absolu, ou signal présent sur un autre canal (avec un bouton
   « Utiliser le canal N » pour corriger en un clic).
3. **Réglages audio** affiche le signal reçu sur **chaque canal** de la carte son :
   repère celui qui bouge quand tu parles.
4. Sous chaque plugin, la ligne « niveau A > B dBFS » montre le niveau à son
   entrée et à sa sortie. Si les deux bougent, le plugin traite bien le son.
   Si tu n'entends pourtant pas l'effet, tu écoutes sans doute le signal direct :
   coupe le monitoring direct de ta carte son, et écoute la sortie choisie dans
   RackLive.
5. Toujours bloqué : bouton **Diagnostic**, puis **Copier le diagnostic**, et
   colle le texte dans la conversation d'assistance.

En ligne de commande, `RackLive.exe --list-devices` liste les pilotes et les
périphériques, avec leurs noms exacts et leurs nombres de canaux.

## Nouveautés de la version 0.5 : compatible avec presque tout le matériel

- **Conversion de fréquence automatique** : l'entrée et la sortie peuvent avoir
  des fréquences différentes (micro USB à 44,1 kHz, sortie à 48 kHz…) et des
  horloges qui dérivent. RackLive rééchantillonne en douceur, sans trous ni clics.
  En ASIO, avec un seul pilote, le signal passe directement, sans conversion ni
  latence ajoutée.
- **Fréquence « Auto »** (par défaut) : RackLive prend celle du périphérique.
- **Périphériques retrouvés avec tolérance** : si Windows renomme une carte (par
  exemple « 2- USB Audio »), RackLive la retrouve quand même. Si elle n'existe pas
  avec le pilote choisi, il prend le périphérique par défaut au lieu de refuser,
  et le signale.
- Changer de pilote remet les choix de périphériques à zéro (périphériques par
  défaut du nouveau pilote). En ASIO, les entrées sont actives d'office.
- Peu de canaux : si la carte en a moins que demandé, RackLive utilise les premiers.
- Tous les formats PCM sont gérés : entiers de 8 à 64 bits, signés ou non, et
  flottants 32 et 64 bits.
- Aucun plugin trouvé : la liste de gauche affiche les dossiers parcourus.

## Nouveautés de la version 0.4 : nouvelle interface

- Design inspiré du matériel de studio : chaque plugin est un module de rack 1U,
  avec une LED d'alimentation (clic : bypass) et des mini-vu-mètres d'entrée et
  de sortie.
- Pont de vu-mètres façon console : LED segmentées avec maintien de crête,
  témoins de saturation (clic pour les effacer) et faders de gain et de volume.
  Le fader se règle au glisser, à la molette, avec Maj pour la précision, et
  revient à 0 dB au double-clic.
- Les scènes (anciens snapshots) sont de gros boutons rétroéclairés en bas de
  l'écran. Clic : rappeler. Clic droit : renommer, remplacer, déplacer, supprimer.
- Clic droit sur le nom d'un module : toutes ses actions.
- Bouton **test** (au-dessus du fader d'entrée) : envoie un signal de 440 Hz
  dans la chaîne, pour vérifier les plugins sans micro.
- L'interface s'adapte aux petites fenêtres. Les contrastes de texte respectent
  au moins 4,5:1.
- Polices intégrées : Barlow Condensed et JetBrains Mono (licence SIL OFL 1.1).

## Nouveautés de la version 0.3

- Diagnostic du trajet du signal : bannière d'explication, vu-mètre par canal
  d'entrée, niveau avant et après chaque plugin, rapport à copier.
- Latence plus stable en WASAPI : un gros paquet de démarrage ne gonfle plus
  le tampon d'entrée.

## Nouveautés de la version 0.2

- **Fin des arrêts en boucle en WASAPI** : les micro-coupures signalées par le
  pilote ne coupent plus l'audio, elles sont seulement comptées (indicateur
  « coupures » en haut). Seule une vraie panne, comme un périphérique débranché,
  relance le flux, en 0,5 s.
- **Fin des sauts** : le tampon d'entrée s'adapte à la taille réelle des paquets
  du pilote, et absorbe aussi la dérive entre deux périphériques différents.
- **ASIO** : choisis « ASIO » comme pilote dans les réglages audio.
- **Analyse des plugins beaucoup plus rapide** : lecture directe de
  `moduleinfo.json` quand le plugin en fournit un, quatre analyseurs en parallèle,
  et un plugin lent ou bloqué ne retarde plus les autres. Les plugins apparaissent
  au fur et à mesure, et le bouton « Arrêter l'analyse » réagit immédiatement.
- **Démarrage immédiat** : la fenêtre s'ouvre tout de suite et la session se
  recharge plugin par plugin.
- Un plugin introuvable au démarrage (licence, disque débranché) reste dans la
  session au lieu d'être effacé.

## Installation

1. Copie `RackLive.exe` où tu veux (par exemple `C:\Program Files\RackLive\`).
2. Double-clic. Comme l'exe n'est pas signé, Windows SmartScreen peut afficher
   « Windows a protégé votre ordinateur » : clique sur **Informations complémentaires**
   puis **Exécuter quand même**.

Rien d'autre à installer. Les réglages sont enregistrés dans
`%APPDATA%\RackLive\` (`session.json`, plus une copie de secours `session.json.bak`).

## Premier lancement

1. La fenêtre **Réglages audio** s'ouvre :
   - **Pilote** : WASAPI (fonctionne avec toutes les cartes son), ou ASIO si ta
     carte en fournit un. En ASIO, choisis ton pilote, puis coche « Utiliser les
     entrées » : un seul pilote ASIO peut être actif à la fois, donc l'entrée et
     la sortie viennent du même.
   - **Entrée** : ton interface audio. Pour un micro, choisis son canal puis clique
     sur **Mono** (même canal à gauche et à droite).
   - **Sortie** : ce qui part vers OBS (la sortie de ton interface, ou un câble
     audio virtuel comme VB-Cable).
   - **Fréquence** : « Auto » convient presque toujours (RackLive prend celle
     du périphérique et convertit si l'entrée en utilise une autre).
   - **Tampon** : 256, c'est un bon début. Monte à 512 si tu entends des craquements.
2. **Appliquer et démarrer**.
3. RackLive analyse tes plugins VST3 en arrière-plan, et ils apparaissent au fur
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

### Snapshots

- **+ Capturer l'état actuel** : enregistre les réglages de tous les plugins
  ainsi que leur bypass.
- **Rappeler** : clic sur le nom, ou touches **1 à 9** du clavier.
- **Mettre à jour** : remplace le snapshot par les réglages actuels.
- Double-clic sur un nom pour le renommer.
- **MIDI** : choisis ton contrôleur. Un Program Change 0 rappelle le snapshot 1,
  un Program Change 1 rappelle le snapshot 2, et ainsi de suite.

Les snapshots suivent les plugins, pas leur position : tu peux réordonner la chaîne
sans casser tes snapshots.

### Envoyer le son vers OBS

- Le plus simple : dans OBS, ajoute la **sortie** choisie dans RackLive comme
  source audio (capture de sortie audio).
- Ou bien, installe VB-Cable, choisis « CABLE Input » comme sortie dans RackLive,
  et « CABLE Output » comme micro dans OBS.

## Avant un live : tester un plugin

Depuis l'invite de commandes :

```
RackLive.exe --selftest "C:\Program Files\Common Files\VST3\WaveShell1-VST3 15.0_x64.vst3"
```

Chaque plugin du fichier est chargé, traite une seconde de son, et sa sauvegarde
d'état est vérifiée. Les plugins en échec sont signalés.

## Sécurités intégrées

- Le traitement audio ne fait aucune allocation de mémoire et ne prend aucun verrou.
- Un plugin qui produit des valeurs invalides (NaN) est contourné automatiquement.
  Même chose s'il renvoie des erreurs en continu : il est marqué **EN ERREUR** et
  un clic le réactive.
- La sortie est limitée à +12 dBFS au maximum pour protéger le matériel.
- Si l'interface audio est débranchée, RackLive réessaie de redémarrer toutes les
  3 secondes.
- La session est enregistrée automatiquement (toutes les 5 secondes en cas de
  changement, et à la fermeture).
- L'analyse des plugins se fait dans un processus séparé : un plugin qui plante
  pendant l'analyse est simplement ignoré.

## Limites à connaître

- **VST3 uniquement** : pas de VST2 ni de CLAP. Waves est en VST3, pas de souci.
- **Un plugin qui plante pendant l'utilisation fait planter RackLive.** Les plugins
  tournent dans le même processus que l'application, comme dans la plupart des
  hôtes. Teste-les avec `--selftest` et en conditions réelles avant un live.
- **WASAPI partagé** ajoute environ 10 à 20 ms de latence. Pour le stream, c'est
  sans importance. Pour un retour casque, utilise ASIO : en ASIO, RackLive
  n'ajoute aucune latence en plus de celle du pilote.
- Une seule chaîne stéréo. Pas encore de MIDI vers les plugins (seuls les Program
  Change servent aux snapshots).

## Compiler soi-même (optionnel)

1. Installe Rust depuis https://rustup.rs, puis les « Build Tools for Visual Studio »
   (option C++).
2. Dans le dossier `racklive` :
   - version normale : `cargo build --release`
   - version ASIO (celle fournie) : installe d'abord LLVM (`winget install LLVM.LLVM`),
     puis `cargo build --release --features asio` (le SDK ASIO de Steinberg est
     téléchargé automatiquement).
3. L'exe se trouve dans `target\release\racklive.exe`.

## Tests

`cargo test --release`, avec `RACKLIVE_TEST_PLUGIN` pointant vers un plugin VST3,
lance notamment :
- le routage et les formats d'échantillons ;
- les snapshots, la sauvegarde et le rechargement de session ;
- la simulation des rythmes WASAPI et ASIO, avec dérive d'horloge ;
- un test d'endurance : opérations aléatoires pendant que le thread audio tourne
  (`RACKLIVE_STRESS_OPS`, `RACKLIVE_STRESS_SEED`).

## Licence

Le code source de RackLive est sous licence MIT. Les polices intégrées (Barlow
Condensed, JetBrains Mono) sont sous licence SIL Open Font License 1.1 : voir
`assets/fonts/`. L'exécutable fourni intègre le
SDK ASIO de Steinberg sous sa licence open source GPLv3 : cet exécutable est donc
distribué sous GPLv3. VST et ASIO sont des marques de Steinberg Media Technologies GmbH.
