# Gaudio Rack Live — vers un vrai compagnon de live

_Note de conception du 18 décembre 2026, écrite pour la 0.5 et gardée pour mémoire. Une bonne partie est faite depuis : [NOUVEAUTES.md](../NOUVEAUTES.md) dit ce qui existe, le [README](../README.md) comment s'en servir._

## 1. Où on en est (0.5)

Ce que Rack Live fait déjà bien :

- **Une chaîne** : entrée (micro) → plugins VST3 en série → sortie, en ASIO ou WASAPI.
- **Des scènes** (9 en mode scène) : chacune mémorise l'état complet de chaque plugin et son bypass.
  Rappel au clic, aux touches 1–9 ou par *Program Change* MIDI.
- **Un mode scène** (F11) : plein écran, gros vu-mètres, bouton « Couper la sortie ».
- **Des sécurités** : test d'un plugin avant de l'utiliser (`--selftest`), diagnostic du trajet
  du signal, micro-coupures comptées sans arrêter l'audio, carte débranchée relancée en 0,5 s,
  session sauvegardée avec copie de secours.
- **Aucun plantage** depuis que tu l'utilises : c'est un très bon signe, mais pas encore une preuve.
  La partie 4 propose comment le prouver.

Ses limites, face aux outils pros :

- une seule chaîne, une seule entrée et une seule sortie ;
- une scène rappelle **tout** : impossible de protéger un plugin ou de ne changer que les bypass ;
  le rappel recharge l'état de chaque plugin, ce qui prend du temps et peut s'entendre ;
- pas de liste de morceaux, pas de « scène suivante », pas de notes ;
- MIDI limité au changement de scène ;
- pas de presets par plugin ni de chaînes toutes prêtes ;
- si un plugin plante, toute l'appli tombe (c'est aussi le cas de la plupart des hôtes).

## 2. Ce que font les outils pros

| Outil | Idées à retenir |
|---|---|
| **Waves SuperRack** (SoundGrid et Performer) | Jusqu'à 64 racks stéréo, chacun inséré sur une voie de console. Snapshots avec **portée** (*scope*) et **protection** (*recall safe*) par rack ou par plugin. Presets de rack. Panneau de plugins « chauds » (accès rapide). Navigation entre racks et plugins au MIDI ; rappel de snapshot par *Bank* + *Program Change*, au-delà de 128. Télécommande sur téléphone (mRecall). |
| **Gig Performer** | *Rackspaces* (un jeu de plugins par morceau) et *variations* (plusieurs réglages du même rackspace : clean, crunch, lead). Setlists et parties de morceau. *Widgets* : quelques boutons à l'écran reliés aux paramètres utiles, pilotables au MIDI. Chargement anticipé des morceaux suivants. |
| **Yamaha VST Rack / consoles** | Scènes avec *recall safe* par rack ou par plugin, et focus (ce qu'une scène a le droit de toucher). |
| **Bitwig** | Plugins dans des processus séparés : si un plugin plante, il est rechargé et l'audio continue. En contrepartie : plus de CPU et un peu de latence. |

Ce n'est pas le visuel ni la marque de ces outils qu'on reprend : ce sont leurs **façons de travailler**,
adaptées à Rack Live (une personne, un micro, du live et du stream).

## 3. Propositions

### 3.1 Presets à trois niveaux

1. **Preset de plugin** : une bibliothèque par plugin (« De-esser voix grave », « Comp doux »).
   Enregistrer, renommer, appliquer en un clic, avec un aperçu A/B avant de valider.
2. **Preset de rack** : une chaîne complète réutilisable (« Voix parlée stream », « Chant live »),
   plugins et réglages compris. C'est le point de départ d'un nouveau spectacle.
3. **Scène** : ce qui change pendant le spectacle. Les scènes gagnent :
   - une **portée** : cocher ce qu'elle touche (tel plugin, seulement les bypass, le gain de sortie) ;
   - la **protection** (*recall safe*) : un plugin protégé n'est jamais modifié par une scène
     (le limiteur de sortie, par exemple) ;
   - le **rappel léger** : si seuls les bypass et quelques paramètres changent, ils sont appliqués
     directement, sans recharger l'état du plugin. Rappel instantané et inaudible ;
   - un **fondu** optionnel (gain, mix, envoi d'effet) sur une durée réglable, pour éviter les sauts ;
   - un nom, une couleur, une **note** (« couplet 2 : reverb longue »), un raccourci clavier et MIDI.

### 3.2 Spectacle, setlist et bouton GO

- Un **fichier de spectacle** (`.gaudioshow`) qui regroupe la chaîne, les scènes et la setlist.
  On l'exporte et on l'importe depuis l'interface. Il est sauvegardé automatiquement, avec des versions.
- Une **setlist** : des morceaux, chacun avec ses scènes dans l'ordre (*cue list*).
- Un **bouton GO** (barre d'espace, pédale MIDI) pour passer à la scène suivante, et un retour en arrière.
  L'écran montre toujours la scène en cours et la suivante.

### 3.3 Pages de l'appli

| Page | Rôle |
|---|---|
| **Rack** (existe) | Construire la chaîne, régler les plugins. |
| **Scène** (existe, F11) | Jouer : scène en cours et suivante, GO, vu-mètres, coupure. Rien de modifiable par erreur ; **verrouillage** (sortie par appui long, pas de code à retenir sur scène). |
| **Setlist** | Morceaux, ordre des scènes, notes, durée, couleur. |
| **Routage** | Entrées et sorties de chaque rack : une matrice simple (voir 3.4). |
| **Contrôle** | *MIDI learn* : clic droit sur n'importe quel bouton → « Apprendre », puis toucher le contrôleur. Liste des affectations, pages pour un pédalier. |
| **Contrôles rapides** | 4 à 8 gros boutons reliés aux paramètres choisis (« Reverb », « Delay », « Grave »), visibles aussi en mode scène. L'idée des *widgets* de Gig Performer. |
| **Bibliothèque** | Presets de plugins et de racks, rangés et cherchables. |
| **Santé** | CPU par plugin, latence totale annoncée, coupures, temps de rappel de chaque scène, journal des événements, liste « prêt pour le live » (voir 4.2). |

### 3.4 Plusieurs racks : plan détaillé (écrit le 18/12)

Comme SuperRack Performer, mais à l'échelle d'un PC et d'une carte son : traiter toutes les
entrées et sorties de la carte, une même entrée vers plusieurs racks, plusieurs racks vers une
même sortie.

#### Ce qu'est un rack

| Élément | Détail |
|---|---|
| **Nom et allure** | Nom court (« Voix lead », « Chœurs », « Guitare », « Bus reverb ») ; une couleur d'accent par rack, reprise partout (colonne, en-tête, mode scène) pour le reconnaître d'un coup d'œil. |
| **Entrée** | Un canal (mono) ou une paire (stéréo), choisi parmi **tous** les canaux d'entrée de la carte. La même entrée peut alimenter autant de racks que tu veux : chaque rack lit le même canal, sans copie coûteuse. |
| **Chaîne** | La chaîne de plugins actuelle (ordre, bypass, interfaces, niveaux E/S par plugin). |
| **Gain et ON** | Gain d'entrée, bouton ON (rack contourné), coupure et solo. |
| **Sorties** | Une ou plusieurs paires de sortie de la carte. Plusieurs racks vers la même sortie : leurs signaux s'additionnent, avec un niveau par rack. |
| **Envoi** (plus tard) | Un départ vers un rack d'effets partagé (une réverbération pour toutes les voix). |

#### Aligner les sorties

Si un même signal passe par deux racks qui finissent sur la même sortie (traitement en parallèle),
le rack le plus lent décale le son et crée un filtre en peigne.

- **Case à cocher « Aligner les sorties »** dans la page Routage, cochée par défaut.
- Cochée : chaque rack annonce sa latence (somme des latences de ses plugins) ; les racks plus
  rapides sont retardés pour arriver en même temps que le plus lent **de la même sortie**.
  Le retard ajouté s'affiche par rack (« +2,7 ms pour aligner »).
- Décochée : chaque rack sort le plus tôt possible (utile pour un retour de scène où chaque
  milliseconde compte, quand rien n'est mélangé en parallèle).
- La latence totale par sortie s'affiche dans la page Santé.

#### Pages

| Page | Contenu |
|---|---|
| **Vue d'ensemble** | Une colonne par rack, comme sur la capture de SuperRack : entrée, vu-mètre, gain, ON, liste des plugins (clic = interface), sortie. Pages de 16 racks. |
| **Rack** | L'écran actuel, pour le rack choisi (flèches ou liste pour changer de rack). |
| **Routage** | Grille entrées de la carte × racks, et racks × sorties : une case cochée = une liaison. Case « Aligner les sorties ». |
| **Mode scène** | Les racks en bandeaux de couleur, voyants ON/contourné, gros vu-mètres par sortie, GO. |

#### Scènes, MIDI, session

- La portée des scènes s'étend aux racks : une scène peut toucher tous les racks, certains, ou
  seulement le bypass ; un rack entier peut être **protégé** des scènes.
- *MIDI learn* : ON, coupure et solo de chaque rack.
- Session : une liste de racks. Une session 0.6 s'ouvre comme un seul rack, « Rack 1 », sans rien perdre.

#### Points délicats

- **Processeur** : tous les racks sont calculés dans le même passage audio. Charge affichée par
  rack ; répartition sur plusieurs cœurs seulement si la charge le demande.
- **Nombre de canaux** : limité par la carte (l'Orion en ASIO expose toutes ses entrées et sorties).
- **Sécurité** : un rack en défaut est contourné seul, les autres continuent.

#### Étapes

1. ✓ (0.7.0) **Moteur et routage** : plusieurs racks dans le moteur, une entrée vers plusieurs racks,
   sorties qui s'additionnent, « Aligner les sorties ». L'écran actuel reste celui du rack choisi.
2. ✓ (0.7.0) **Vue d'ensemble et page Routage**, couleur par rack.
3. En partie (0.7.0) : MIDI pour allumer ou couper un rack, scènes qui couvrent tous les racks,
   mode scène avec un bandeau par rack. Reste : scènes limitées à un rack, solo en MIDI.
4. **Revisite graphique** de l'ensemble (voir « En attente »).
5. Plus tard : envois vers un rack d'effets partagé ; plugins isolés en option.

### 3.5 Télécommande

Une page web servie par Rack Live sur le réseau local, à ouvrir sur un téléphone :
GO, scène précédente et suivante, coupure, contrôles rapides. Réseau local uniquement,
avec un code affiché à l'écran pour s'appairer. Pas d'appli à installer.

### 3.6 Deux écrans

Le mode scène peut s'ouvrir sur un second écran (ou une tablette en écran étendu) pendant que
la fenêtre de réglage reste sur le premier.

## 4. Comment dire qu'il est « fiable en live »

« Jamais planté chez moi » compte, mais c'est un témoignage. Pour l'affirmer publiquement,
il faut des **mesures que tout le monde peut refaire**.

### 4.1 Critères mesurables

| Critère | Objectif proposé | Comment le mesurer |
|---|---|---|
| Endurance | 8 h sans coupure ni plantage, puis 24 h | Mode « répétition » : l'appli tourne seule, rappelle les scènes en boucle et écrit un rapport |
| Coupures audio | 0 en 8 h au tampon choisi (ex. 128 à 48 kHz) | Compteurs déjà présents, à journaliser |
| Charge CPU | Moins de 60 % en crête sur la machine de scène | Mesure déjà présente, à garder par plugin |
| Rappel de scène | Moins de 20 ms et inaudible pour un rappel léger | Temps déjà mesuré, à afficher dans la page Santé |
| Carte débranchée et rebranchée | Le son revient seul en moins de 2 s | Test manuel répété |
| Plantage d'un plugin | Le son revient seul, session intacte, en moins de 5 s | Voir 4.3 |
| Démarrage | De l'allumage du PC au son en moins de 30 s, sans clic | Lancement avec Windows, démarrage audio automatique (existe déjà) |
| Sauvegarde | Jamais de session perdue ou corrompue | Écriture atomique, versions, test de coupure brutale |

On pourrait en faire trois niveaux affichés dans le README : **Répétition** (1 h), **Concert** (8 h),
**Tournée** (24 h + tests de pannes). Chaque version publiée dirait quel niveau elle a passé, et sur
quelle machine.

### 4.2 Liste « prêt pour le live » dans l'appli

La page Santé vérifie et explique, sans rien changer tout seul :

- mode d'alimentation Windows sur « Performances élevées » ;
- mise en veille sélective USB désactivée ;
- notifications coupées (mode Ne pas déranger) et mises à jour Windows en pause ;
- même fréquence d'échantillonnage pour l'entrée, la sortie et le pilote ;
- aucun plugin non testé dans la chaîne ;
- latence totale (tampon + plugins) annoncée en millisecondes.

### 4.3 Survivre au plantage d'un plugin

Trois étapes, de la plus simple à la plus lourde :

1. **Relance automatique** : un petit programme gardien relance Rack Live s'il disparaît, recharge
   la dernière session et la dernière scène. Objectif : son revenu en moins de 5 s.
2. **Démarrage sans risque** : si un plugin a fait planter le chargement, il est mis en quarantaine
   et l'appli démarre sans lui, en le signalant. Plus jamais de boucle de plantages au démarrage.
3. **Plugins isolés** (optionnel, par plugin) : un plugin jugé fragile tourne dans un processus à part,
   comme dans Bitwig. S'il plante, seul lui est rechargé. Coût : un peu de CPU et de latence, donc
   seulement pour les plugins qui le méritent.

## 5. Ordre proposé

| Version | Thème | Contenu | Taille |
|---|---|---|---|
| **0.6** ✓ (0.6.1 publiée) | Compagnon de scène | Scènes avec portée, protection, rappel léger et notes ; bouton GO ; *MIDI learn* (scènes, bypass, coupure) ; verrouillage du mode scène ; journal | moyenne |
| **0.7** ✓ (0.7.0) | Multi-racks | Plusieurs racks (une entrée vers plusieurs racks, plusieurs racks vers une sortie), routage, « Aligner les sorties », vue d'ensemble ; envois et plugins isolés ensuite (plan en 3.4) | grosse |
| **0.8** | Spectacle | Fichier de spectacle (export, import, versions) ; setlist ; presets de plugins et de racks ; contrôles rapides | moyenne |
| **0.9** | Fiabilité prouvée | Page Santé et liste « prêt pour le live » ; mode répétition et rapport d'endurance ; gardien et démarrage sans risque | moyenne |
| **1.0** | Confort | Télécommande sur téléphone ; second écran ; fondus entre scènes | moyenne |

Le multi-racks devait venir en dernier ; Guillaume a décidé le 18/12 de l'avancer : il arrive en 0.7.

### En attente (demandé par Guillaume le 18/12)

- ~~Meilleure gestion des racks~~ : fait en 0.7.0 (plan en 3.4).
- **Revisite graphique** de l'interface.

À reprendre quand Guillaume le décide.

## Sources

- [Waves, SuperRack](https://www.waves.com/SuperRack) et [contrôle MIDI de SuperRack](https://www.waves.com/support/how-to-control-sprk-with-midi)
- [ProSoundWeb, annonce de SuperRack Performer](https://www.prosoundweb.com/waves-introduces-new-superrack-performer-application-for-live-sound/)
- [Manuel SuperRack SoundGrid (presets de rack, recall safe, plugins chauds)](https://manualslib.com/manual/2513634/Waves-Superrack-Soundgrid.html?page=96)
- [Yamaha VST Rack, fenêtre Scene](https://manual.yamaha.com/pa/software/vstrack/ug/en/05_scene_en.html)
- [Gig Performer, rackspaces et variations](https://gigperformer.freshdesk.com/support/solutions/articles/47001237767-questions-about-rackspaces-and-variations) ; [Sound On Sound, test de Gig Performer 4](https://www.soundonsound.com/reviews/gig-performer-4)
- [Bitwig, protection contre les plantages de plugins](https://bitwig.com/support/technical_support/what-is-plug-in-crash-protection-26) ; [Ardour, pourquoi pas de protection](https://ardour.org/plugins-in-process.html)

## Micro traité pour Discord, OBS et les jeux (prioritaire)

_Codé le 20 décembre 2026 (0.7.1, dossier `micro/`), essais automatiques réussis. Essayé dans Windows 11
le même jour : le son arrive sans trou ni clic, et ça marche dans Discord._

**Besoin** : le son traité par Rack Live doit se choisir comme un micro dans Discord, sans câble virtuel
ni routage dans la carte son.

**Pistes écartées**

- Pilote maison qui ajoute un nouveau micro : Windows n'accepte qu'un pilote signé par Microsoft, et
  l'envoi demande un certificat EV payant.
- Pilote libre « Virtual Audio Driver » : sa version signée est refusée par Windows 11 chez plusieurs
  utilisateurs (code 52, ticket 13 sans réponse).
- VB-Cable : exclu.

**Piste retenue : un effet Windows (APO) sur une entrée existante**, comme Gaudio FIR DSP le fait déjà
sur une sortie. Windows charge notre module sur l'entrée choisie ; il remplace ce qu'elle capte par la
sortie de Rack Live. L'effet de type EFX s'applique à toutes les applis, même en flux « raw ».

**Toujours au choix, rack par rack** (décision de Guillaume, 20 décembre) : sorties de la carte
(retour vers une console, insert), sortie Micro Windows, ou les deux. Désactivé par défaut : tant que
personne ne l'active, rien n'est installé dans Windows. Plusieurs sorties Micro Windows possibles,
une par entrée Windows disponible. L'envoi vers Windows ne retarde jamais les sorties de la carte.

1. Nouvelle sortie **Micro Windows** dans le routage, à côté des paires de la carte.
2. L'utilisateur choisit l'entrée Windows qui la porte : une entrée inutilisée de la carte, renommée
   « Gaudio Rack Live », ou son seul micro. Dans ce second cas, le module transmet d'abord le son
   brut à Rack Live, sinon on retraiterait le son déjà traité.
3. Échange du son entre Rack Live et le module par une mémoire partagée, avec rattrapage de la dérive
   d'horloge (`input_stage.rs` sait déjà le faire).
4. Rack coupé : silence. Rack Live fermé : au choix, micro brut ou silence.
5. Installation et retrait par un bouton (droits administrateur une fois, son Windows coupé environ
   une seconde), valeurs d'origine sauvegardées puis remises.

**Reste à vérifier** : latence ajoutée, tenue après une vraie mise à jour du pilote, micro USB unique. Limites connues : il faut au moins une entrée
Windows, et les applis qui ouvrent le micro en mode exclusif ou en ASIO passent à côté.
