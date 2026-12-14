# Nouveautés

## Prochaine version : Gaudio Rack Live

- Nouveau nom, et visuel commun aux outils Gaudio (police Inter Tight).
- Mode scène en plein écran (F11).
- Les réglages de RackLive sont repris au premier lancement ; l'ancien dossier n'est pas modifié.
- Licence GPL-3.0 (MIT auparavant).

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
