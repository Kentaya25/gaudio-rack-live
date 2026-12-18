# Nouveautés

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
