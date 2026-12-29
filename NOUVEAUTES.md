# Nouveautés

## Version 0.10.0 : plus sûr sur scène, tout s'annule

- **Les mots du métier** : MUTE ALL, MASTER, INSERTS, SENDS, DIM, CLIP, SAFE, MIX (dry/wet), MIDI LEARN, buffer,
  dropouts. Ce qui est gravé sur une console se lit comme sur une console ; les phrases restent en français.
- **Annuler et rétablir** : Ctrl+Z et Ctrl+Y, ou les deux flèches en haut. Un rack, un plugin, une scène ou un
  câble retiré par erreur revient avec ses réglages. Un rappel de scène, un bypass, un nom ou une couleur
  s'annulent aussi.
- **MUTE ALL est sur toutes les pages, et sur la touche F9**, même pendant que tu écris un nom,
  en MIDI LEARN, ou sous une alerte. Une sortie coupée se voit partout, pas seulement dans la Console.
- **Arrêter l'audio demande confirmation** : plus moyen de tout couper d'un clic à côté.
- **Un dropout se dit quand il arrive**, avec son heure, puis il ne reste que le compte.
- **DIM et MONO se voient sur toutes les pages**, Jouer compris : plus moyen de les oublier allumés.
- **Un problème reste affiché tant qu'il n'est pas réglé**, avec le bouton de la page où le régler.
  Si plusieurs arrivent, le compte des autres est écrit et le bouton JOURNAL les montre tous.
- **Le son de test ne peut plus partir ni rester allumé par erreur** : il demande confirmation, il est annoncé
  en haut de la page, et s'arrête tout seul quand tu quittes la page Rack ou que tu passes en mode Jouer.
- **« Au prochain GO » compare avec ce que tu entends vraiment**, mix compris. La scène en cours dit si tu
  l'as modifiée depuis.
- **Une commande MIDI que personne n'écoute se voit** : appareil éteint, débranché, pris par un autre logiciel ou
  mauvais canal. La raison est écrite, avec quoi faire, et GO le dit aussi. En MIDI LEARN, un bouton mène à
  la page qui allume ta pédale.
- **Console** : un clic sur le nom d'un plugin le choisit, son voyant fait le bypass, un double-clic ouvre son
  interface. Huit racks tiennent d'un coup sur un écran de 1600 de large, et chaque rack a son bouton ···.
  Ajouter, dupliquer ou renommer un rack se fait sans quitter la page.
- **Chrono du concert** : dans la Console, un clic dessus permet de le remettre à zéro.
- **Routing** : une sortie débranchée puis rebranchée retrouve son niveau, au lieu de repartir à 0 dB.
- **Nouvelle assignation MIDI** : la fenêtre écoute dès qu'elle s'ouvre, une lettre du clavier s'apprend aussi, et la
  pédale ne lance plus une scène derrière elle.
- **Câbles** : deux clics suffisent pour brancher, un sur l'entrée ou la sortie, un sur le rack. Tirer le câble
  marche toujours. Au clavier, Tab puis Entrée choisit un câble.
- **Rack** : RÉESSAYER remonte un plugin mis de côté, avec ses réglages. ARRÊTER LE SCAN arrête la recherche de
  plugins en cours.
- **Tout au clavier** : Tab passe d'un réglage à l'autre, les flèches le bougent, Maj pour aller plus fin. Suppr
  retire le plugin choisi (avec confirmation) ou le câble choisi. Ctrl+S enregistre tout de suite.
- **Plus de scène lancée par erreur** : Espace et les chiffres jouent seulement là où tu vois GO (Jouer, Scènes,
  Console), les flèches dans Jouer et Scènes. Page préc. et Page suiv., celles des pédales, marchent partout.
- **Taille du texte** : trois tailles dans Réglages, ou Ctrl + et Ctrl −.
- **Réglages** : ce que tu as changé sans l'appliquer reste signalé. Une page AIDE rassemble les premiers pas,
  tous les raccourcis et les mots du métier expliqués. Le dossier de plugins se choisit dans une fenêtre, et un
  plugin refusé dit pourquoi en clair.
- **Confirmations plus claires** : elles nomment ce qui part, et le bouton choisi au départ est toujours ANNULER.
- **Corrigé** : dans Jouer, appuyer sur Tab rendait la barre d'espace et la pédale muettes.
- **Corrigé** : la page ne se décale plus quand une alerte apparaît.

## Version 0.9.9 : Routing, MIDI, Projets et Réglages refaites

- **Toutes les pages ont maintenant la même tête** : panneaux sombres, racks en argent avec leur couleur, menu de gauche.
- **Routing** : GRILLE ou CÂBLES se choisit à gauche, avec TOUT pour voir tous les canaux de la carte. Les niveaux d'entrée et de sortie se voient sur la page, une barre fait défiler les sorties.
- **MIDI** : les appareils et leurs réglages à gauche, les assignations au milieu, ce qui arrive en direct à droite. Chaque appareil compte ses propres assignations.
- **Projets** : le projet ouvert montre ses racks et ses scènes par leur nom ; un clic sur un rack l'ouvre.
- **Réglages** : une partie à la fois (carte son, affichage, plugins, diagnostic), sans faire défiler. Les plugins ignorés par l'analyse sont listés avec la raison.

## Version 0.9.8 : la page Scènes refaite

- **Corrigé : le GO repartait à la première scène** quand tu déplaçais une scène, ou quand tu supprimais
  celle en cours. Maintenant, GO continue là où tu en étais.
- **Glisse une scène pour la déplacer** dans le conducteur. Sa pédale, sa note ou sa touche la suit ; si tu
  la supprimes, sa commande est oubliée au lieu de passer à la scène voisine.
- **Le conducteur ressemble à celui de Jouer** : la scène en cours en jaune, la suivante en vert. Le
  bouton ··· ouvre le même menu que le clic droit.
- **« Modifier la scène » s'ouvre dans la page**, sans fenêtre par-dessus : GO, le conducteur et les racks
  restent sous la main. Les plugins sont rangés par rack, et une case règle tout un rack d'un coup.
  Pendant ce temps, Espace et les touches du concert attendent.
- **Apprendre une touche du clavier** pour une scène marche aussi pendant que tu la modifies.
- **« Remplacer par les réglages actuels » demande confirmation**, avec le nom de la scène.
- **Les racks parlent comme la Console** : MUET, MUET PAR SOLO, SOLO, SATURE, BYPASS. Ils restent visibles
  sur un petit écran.
- **Deux colonnes à cacher ou montrer** : AU GO et RACKS. Ton choix est gardé à la réouverture.
- Le bouton PLEIN ÉCRAN disparaît : JOUER fait la même chose, et F11 marche toujours.

## Version 0.9.7 : la page Rack refaite

- **Tes racks en liste**, à gauche, avec leur niveau et leur état : MUET, MUET PAR SOLO, SOLO, SATURE,
  BYPASS. Les mêmes mots que dans la Console et dans Jouer.
- **Pose un plugin où tu veux** : glisse-le depuis la bibliothèque, sa place s'ouvre entre deux autres.
  Un plugin que tu viens de monter est choisi tout de suite, prêt à régler.
- **Un plugin introuvable garde sa place** dans le rack et ses réglages. Il est marqué INTROUVABLE : tu
  peux le déplacer ou le retirer, et il revient tout seul une fois réinstallé.
- **Trois colonnes à cacher ou montrer** : RACKS, BIBLIO, UNITÉ. Ton choix est gardé à la réouverture.
- **Entrée et sortie du rack toujours visibles**, en haut et en bas, même avec beaucoup de plugins. Le
  volume est un vrai fader couché, avec sa graduation et la crête en chiffres.
- **Tout tient dans une fenêtre de 1200 × 640**, même avec le bandeau rouge AUDIO ARRÊTÉ.
- **BYPASS partout** au lieu de « contourné » et « éteint » dans la page Rack, la Console et les menus.
- **Corrigé** : le bouton FERMER d'un plugin ramenait sa fenêtre devant au lieu de la fermer.

## Version 0.9.6 : Jouer, lisible à deux mètres

- **La page du concert est refaite** (F11 ou JOUER) : le nom de la scène en cours en très grand, et celui
  de la suivante dans le GO. Un nom long passe sur deux lignes au lieu d'être coupé.
- **En haut** : l'heure, le temps depuis le début du concert et le niveau du maître, crête en chiffres.
- **Si rien ne sort, toute la barre du haut devient rouge** : AUDIO ARRÊTÉ, AUCUN SON D'ENTRÉE ou SORTIE
  COUPÉE, avec le bouton pour réagir. Le reste de la page ne bouge pas. Avant, une panne se voyait à
  peine dans Jouer.
- **GO sans audio** : il perd son vert, mais il rappelle quand même la scène.
- **Conducteur** : la scène en cours et la suivante restent toujours visibles, même avec 36 scènes.
- **Racks** : les mêmes mots que dans la Console (MUET, MUET PAR SOLO, SOLO, SATURE, BYPASS). Un clic sur
  SOLO l'annule, un clic sur SATURE l'efface. Seize racks tiennent d'un coup sur un grand écran.
- **Plus rien à modifier par erreur** : capturer une scène ou changer un pense-bête se fait dans la page
  Scènes. « Modifier la scène » se ferme en entrant dans Jouer, pour ne plus bloquer Espace ni la pédale.

## Version 0.9.5 : la Console refaite

- **AFFICHER** : dans le menu de gauche, montre ou cache ENTRÉE, CHAÎNE, DÉPARTS et FADER pour tous les
  racks. Un clic sur une bande CHAÎNE ou DÉPARTS fait la même chose.
- **Petit écran** : ce qui ne tient pas se replie tout seul, et les faders gardent une vraie course.
- **Une panne se voit de partout** : un bandeau rouge dit pourquoi rien ne sort, sur toutes les pages, avec
  le bouton pour redémarrer. Si la carte ne s'ouvre pas, Rack Live réessaie tout seul ; « Arrêter
  l'audio » y met fin.
- **L'état au-dessus de chaque rack** : MUET, SATURE ou BYPASS (rack éteint : le son passe sans plugins).
- **Vumètres** : vert, jaune, puis rouge à partir de −3 dB, avec la crête en chiffres.
- **Plus de 8 racks** : un clic sur une banque les amène à gauche ; une barre montre où tu en es.
- **Couleurs des racks adoucies**, pour que le rouge reste réservé aux alertes.
- **En bas** : carte, fréquence, tampon, latence, CPU et coupures, toujours au même endroit.
- Page Rack : dans une petite fenêtre, les boutons de la colonne de droite ne se chevauchent plus.

## Version 0.9.4 : les projets

- **Un projet garde tout ton travail dans un fichier** : racks, plugins et leurs réglages, volumes,
  routing, MIDI et toutes les scènes. Ils sont rangés dans Documents › Gaudio Rack Live.
- **Son nom est en haut de la fenêtre** : un clic ouvre le panneau pour le renommer, en créer un, en
  ouvrir un autre, l'enregistrer sous un autre nom ou en exporter une copie. La page **PROJETS** montre
  la même chose en grand, avec le contenu du projet ouvert.
- **Rien à enregistrer** : ça se fait tout seul, comme avant. Ton travail d'aujourd'hui devient
  « Mon projet » à la première ouverture.
- **Revenir à l'ouverture** : le projet redevient comme quand tu l'as ouvert.
- **D'un ordinateur à l'autre** : avant d'ouvrir un projet venu d'ailleurs, Rack Live montre les plugins
  et les sorties qui manquent. Un plugin absent garde sa place et ses réglages. La carte son reste
  celle de l'ordinateur.
- **Clé USB retirée, fichier abîmé** : le travail reste sur l'ordinateur, et Rack Live le dit.
- **Rack Live sur Mac, en version d'essai** : puce Apple (M1 ou plus récent). Il s'ouvre et passe tous
  les essais automatiques ; il n'a pas encore joué avec une vraie carte son.
- Sécurité : installer ou retirer la Sortie Windows ne se fie plus qu'aux vrais dossiers de Windows.
- **Un menu ouvert bloque les touches de jeu** : Espace ne lance plus GO derrière lui.

## Version 0.9.3 : solide sur scène

- **Un plugin qui plante ne coupe plus le son** : il est contourné aussitôt, passe en erreur (rouge),
  et tout le reste continue. **RÉESSAYER** le recharge à neuf, avec ses derniers réglages.
- **Rack Live se relance tout seul** s'il tombe quand même : il recharge ta session et redémarre le son
  s'il tournait. Un plugin qui fait tomber l'appli deux fois de suite est laissé de côté pour cette fois ;
  il reste dans ta session, à sa place. Fermer Rack Live ou finir sa tâche ne le relance jamais.
- **Un plugin qui bloque le son** plus de 5 secondes : Rack Live se relance sans lui.
- **Un plugin qui gèle Rack Live en se chargeant** : finis la tâche et rouvre, il est laissé de côté pour
  cette fois. Avant, il pouvait empêcher Rack Live de s'ouvrir. Un plugin qui gèle la fermeture ne la
  retient plus que 15 secondes.
- **Carte son débranchée** : Rack Live attend son retour et repart avec elle. Il ne bascule plus sur les
  haut-parleurs de l'ordinateur, et il le fait même si le démarrage automatique est décoché.
- **Les boutons tournés dans la fenêtre d'un plugin sont sauvegardés** quelques secondes après. Avant,
  il fallait fermer Rack Live ou changer autre chose.
- **Coupure de courant** : la session est écrite jusque sur le disque, et un fichier abîmé ne remplace
  plus la copie de secours. Disque plein : Rack Live le dit, garde l'ancienne session et réessaie.
- Le journal nomme le plugin responsable d'un plantage.
- Sécurité : l'installateur n'utilise que les vrais outils de Windows, jamais un programme du même nom
  posé à côté de lui dans Téléchargements.

## Version 0.9.2 : toutes les sorties, et le nombre de racks que tu veux

- **Toutes les sorties de la carte** sont proposées, et toutes ses entrées : Rack Live ouvre tous les
  canaux que la carte annonce. Brancher une sortie plus haute ne relance plus l'audio.
- **Stéréo ou mono, au choix** : dans le menu Sortie d'un rack, chaque ligne « Carte 5-6 » a trois cases,
  5-6 en stéréo, 5 ou 6 seule en mono (gauche et droite mélangées). Un deuxième clic débranche.
  Même choix dans la Console, le Rack et le Routing (« + Autre sortie »).
- Une sortie qui passe de stéréo à mono garde son volume, sa coupure et le niveau envoyé : pas de saut.
- **Console** : une sortie mono a sa tranche, avec un seul vumètre.
- **Vumètres plus vifs dans toute l'appli** : la barre retombe vite, un trait reste en haut un court
  instant puis redescend. Le chiffre de crête reste 1,5 s, le temps de le lire.
- **Réglages** : les vumètres de toutes les sorties de la carte, sous ceux des entrées.
- **Le nombre de racks que tu veux** : Réglages › Racks dans le projet, avec « − » et « + », ou les
  raccourcis 2, 4, 8, 16, 24 et 32. Seuls des racks vides sont retirés, jamais un rack qui sert.
  Huit racks, c'est le départ d'un projet, pas un minimum.
- **Console** : bouton **RETIRER** pour enlever le rack choisi, avec une confirmation. Le rack choisi a
  un cadre blanc (un clic sur son nom le choisit).
- Corrigé : l'installateur pouvait arrêter Rack Live d'un coup au lieu de le fermer proprement.
- Corrigé : les racks retirés revenaient à la réouverture du projet.
- Corrigé : le bouton Mono du maître envoyait une sortie mono aussi dans le canal voisin.

## Version 0.9.1 : huit racks prêts à patcher

- **8 racks dans chaque projet**, même ancien : les racks en plus sont vides, sans entrée et éteints.
  Choisis une entrée et le rack s'allume, branché sur la sortie 1-2. « + Rack » prend d'abord un rack vide.
- **Réglages › Racks dans le projet** : 8, 16, 24 ou 32. En choisir moins ne retire que des racks vides.
- **Console** : barre de défilement des racks, sorties et maître toujours à droite, et **banques de 8**
  dans le menu de gauche (1-8, 9-16…). Le menu de gauche reste en place quand la page défile.
- **Retirer un plugin** depuis la Console (clic droit › Retirer du rack…), avec une confirmation.
  Corrigé : « Retirer » ne retirait rien depuis le clic droit du Rack.
- Corrigé : renommer un rack (double-clic sur l'onglet, ou clic droit › Renommer), Échap annule.
- Plugin de la Console : un clic le contourne, un double-clic ouvre son interface (sans le contourner
  au passage).
- **Supprimer une scène** demande une confirmation. Le double-clic sur une scène ne la renomme plus
  (clic droit › Renommer).
- Espace et les autres raccourcis ne jouent plus derrière une fenêtre ou un menu ouvert.
- Molette : un cran = un pas sur les boutons et les faders, et la page ne défile plus en dessous.
- En mode scène, la fenêtre « Modifier la scène » s'affiche bien.
- « Couper tout » est noté dans le journal. Clic droit d'un rack : commande MIDI du solo.
- Fenêtre : s'ouvre en grand, **taille minimale 1200 × 640** pour que tout reste lisible.
- **Corrigé : plantage à la fermeture** avec certains plugins (Raum de Native Instruments, Waves) :
  Rack Live les décharge maintenant comme le prévoit la norme VST3. La session était déjà enregistrée,
  mais Windows notait un plantage à chaque fermeture.
- **Mise à jour** : l'installateur ferme Rack Live proprement (session enregistrée) au lieu de l'arrêter
  de force.

## Version 0.9.0 : une vraie console

- **Console** (F1) façon console de studio : une tranche argentée par rack, de haut en bas comme le son.
  Entrée, **trim** et Ø ; la chaîne de plugins ; les départs ; le **choix de la sortie** juste au-dessus
  de S et M ; un vrai fader avec son vumètre (crête chiffrée, saturation en rouge).
- **Tranches de sortie** (volume, M, alignement) et **maître sur fader** (Mono, Atténuer, Couper tout).
- **En haut de la Console, au choix** (dans Réglages) : l'état de chaque rack (par défaut), le conducteur
  des scènes avec Précédente et GO, ou rien pour des faders plus grands.
- **Menu des pages à gauche** : Console, Rack, Scènes, Routing, MIDI, Réglages, Jouer.
- **Rack** : la baie du rack choisi, une unité par plugin, avec la **charge de chaque plugin**.
- **Scènes** : le conducteur, la scène en cours avec son temps, ce qui change au GO, Précédente et GO.
  Le mode scène (F11) montre cette page en plein écran.
- **Routing** (l'ancien Routage) : en grille à cases ou en câbles, et la Sortie Windows en bas.
- **MIDI** : plusieurs appareils écoutés en même temps (chacun allumé ou non, avec son canal), les
  **touches A à Z du clavier** comme déclencheurs, et le mode **« Apprendre partout »** en ambre :
  clique ce que tu veux piloter, puis touche ta pédale, ton contrôleur ou une touche.
- **Réglages** devient une page : carte son avec le signal reçu sur chaque canal, affichage, dossiers
  VST3, diagnostic et journal. Elle remplace les fenêtres Réglages audio et Diagnostic.

## Version 0.8.1 : une console qui gère tout

- **Console** (F1, la page d'accueil) : une tranche par rack, qui se lit de haut en bas comme le son.
  Marche, entrée, gain et phase ; la chaîne avec le **dosage** de chaque plugin (glisse sur le %) ;
  les **départs**, avec un niveau pour chaque sortie (carte ou Sortie Windows) ; le fader, Muet et Solo.
- **Dosage par plugin** : de 100 % (tout traité) à 0 % (son direct), sans effet de peigne. Les scènes
  le rappellent.
- **Barre des pages à gauche** : Console, Rack, Scènes, Patch, MIDI (F1 à F5), puis Réglages et Jouer.
- En haut, sur toutes les pages : **le rack choisi** (clic ou Ctrl+Tab pour changer), l'audio, la scène
  en cours en jaune, GO et Couper tout.
- Couleurs : cyan = traitement, magenta = départs, jaune = scènes.

## Version 0.8.0 : nouvelle interface « Régie »

- **Barre du haut à onglets** (F1 à F5) : Racks, Vue d'ensemble, Routage, Show, MIDI. Toujours visibles :
  l'état de l'audio, la scène en cours et la suivante, GO et « Couper tout ».
- **Racks** : la liste des racks à gauche (M pour couper d'un clic), la bibliothèque rangée par type ou
  par marque (glisse un plugin sur le rack), le rack en 12 ou 24 U avec une ligne par plugin (famille,
  ce que les scènes en font, MIDI, latence, activité), et la fiche du plugin choisi à droite.
- **Vue d'ensemble** en tranches de console : entrée en haut, chaîne (un clic contourne un plugin),
  fader de sortie et indicateurs avec un trait au niveau d'entrée, gros bouton Couper.
- **Routage en câbles** : entrées › racks › sorties. Tire un câble pour brancher, clique-le pour voir
  son retard ou le retirer.
- **Show** : le conducteur des scènes, la scène en cours avec son pense-bête, ce qui va changer au GO,
  un grand GO et les racks en accès direct. F11 ou « Plein écran » : le mode scène, verrouillable.
  La barre de scènes du bas disparaît : tout est dans cette page.
- **Assignations MIDI** : une ligne par commande, le dernier message reçu, et un éditeur en quatre
  étapes (déclencheur, action, cible, réaction).
- Le « Micro Windows » s'appelle maintenant **Sortie Windows**.

## Version 0.7.1 : micro traité pour Discord, OBS et les jeux

- **Micro Windows** (facultatif, page Routage) : envoie un rack dans une entrée Windows, que les applis
  choisissent comme un micro. En plus ou à la place des sorties de la carte, rack par rack.
- Marche avec une entrée inutilisée de la carte son ou avec un micro unique.
- Rack Live fermé : micro brut ou silence, au choix. Un bouton retire tout et rend l'entrée comme avant.
- Aide mieux visible : en-tête de rack sur deux lignes, boutons « Mode scène » et « MIDI » en haut.

## Version 0.7.0 : plusieurs racks

- **Plusieurs racks**, chacun avec son nom, sa couleur et sa chaîne de plugins.
  « + Rack » ajoute un rack vide ; clic droit sur son onglet : renommer, couleur, dupliquer
  (mêmes plugins et réglages), déplacer, retirer.
- **N'importe quelle entrée** de la carte, en mono ou en stéréo. La même entrée peut nourrir
  plusieurs racks (voix sèche d'un côté, voix traitée de l'autre).
- **Plusieurs racks vers la même sortie** s'additionnent ; un rack peut aussi partir vers
  plusieurs sorties.
- **Par rack** : gain d'entrée, volume, ON (éteint, le signal passe sans traitement), coupure
  et solo.
- **Aligner les sorties** (coché par défaut) : sur une même sortie, les racks rapides attendent
  le plus lent, pour éviter l'effet de filtre en peigne. Le retard ajouté s'affiche.
- **Vue d'ensemble** : tous les racks en colonnes, avec leurs niveaux, leurs plugins (clic sur la
  diode : bypass, clic sur le nom : interface), leur latence et leur charge.
- **Routage** : l'entrée et les sorties de chaque rack, la case « Aligner les sorties », et un
  résumé de ce qui arrive sur chaque sortie avec sa latence.
- **Commandes MIDI** pour allumer ou couper un rack (clic droit sur l'onglet, ou fenêtre MIDI).
- Les scènes et le mode scène couvrent tous les racks ; le mode scène affiche chaque rack dans sa couleur.
- Les canaux ne se choisissent plus dans les Réglages audio : chaque rack a les siens (page Routage).
- Une session 0.6 s'ouvre telle quelle dans « Rack 1 ».

## Version 0.6.1 : écran allégé

- Écran allégé : les phrases d'aide permanentes disparaissent ; au survol, la petite ligne en bas dit à quoi sert l'élément (bulles d'aide comprises).
- Plus d'alerte « le signal arrive sur un autre canal » : tu sais ce que tu as branché.

## Version 0.6 : Gaudio Rack Live, compagnon de scène

- **GO** : Espace, Page suivante ou flèche droite rappelle la scène suivante ; Page
  précédente ou flèche gauche, la précédente. Boutons « Précédente » et « GO Suivante »
  sous les scènes.
- **Scènes plus fines** : pour chaque plugin, une scène change les réglages et le bypass,
  le bypass seulement, ou rien du tout. Chaque scène a une note (pense-bête).
- **Plugins protégés** : clic droit sur un module, « Protéger des scènes ». Aucune scène
  ne le modifie plus.
- **Rappel léger** : un plugin déjà réglé comme dans la scène n'est pas rechargé ; le
  temps de rappel et le nombre de plugins rechargés s'affichent.
- **Commandes MIDI apprises** : scène suivante, précédente, coupure, une scène précise,
  bypass d'un plugin. « Apprendre », puis appuyer sur la pédale (note ou CC).
- **Mode scène** : bandeau « en cours » avec la note, scène suivante et gros bouton GO ;
  au-delà de 9 scènes, la grille suit la scène en cours.
- **Verrouillage du mode scène** : Échap, F11 et la fermeture de la fenêtre sont bloqués ;
  on déverrouille en maintenant le bouton 1,5 s.
- **Journal** daté (Diagnostic › Journal, et journal.txt) : scènes, coupures, pannes,
  commandes. Un arrêt brutal de la séance précédente est signalé au lancement.
- Correction : un nom de scène trop long pouvait figer l'affichage du mode scène.
- Les sessions 0.5 se relisent telles quelles (les anciennes scènes modifient tout, comme avant).
- Nouveau nom, et visuel commun aux outils Gaudio (police Inter Tight).
- Mode scène en plein écran (F11).
- Les réglages de RackLive sont repris au premier lancement ; l'ancien dossier n'est pas modifié.
- Licence GPL-3.0 (MIT auparavant).

## Version 0.5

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

## Version 0.4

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

## Version 0.3

- Diagnostic du trajet du signal : bannière d'explication, vu-mètre par canal
  d'entrée, niveau avant et après chaque plugin, rapport à copier.
- Latence plus stable en WASAPI : un gros paquet de démarrage ne gonfle plus
  le tampon d'entrée.

## Version 0.2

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
