# Projets : conception

Validé le 22/12/2026 sur maquettes : le nom du projet dans la barre du haut **et** une page Projets.

## But

Enregistrer, ouvrir et exporter tout son travail dans un fichier, comme le « show » d'une console :
préparer un concert, en garder plusieurs, les emmener sur un autre ordinateur (PC ou Mac).

## Ce qui est décidé

- **Un projet = un fichier `.racklive`**, dans Documents › Gaudio Rack Live.
- **Dans le projet** : racks, plugins et leurs réglages, volumes, routing, MIDI, scènes.
- **Reste à l'ordinateur** : carte son, tampon, dossiers VST3, affichage.
- **Enregistrement automatique**, comme avant. « Non enregistré » si le fichier ne répond plus.
- **Nouveau** (vide, ou copie du projet ouvert), **Ouvrir**, **Enregistrer sous** (on continue dans la
  copie), **Exporter** (une copie ailleurs, on ne change pas de projet), **Retirer** (corbeille),
  **Revenir à l'ouverture**.
- **Ouvrir pendant que l'audio tourne** : demandé d'abord, le son s'arrête puis repart. En mode Jouer :
  le nom est affiché, verrouillé.
- **Projet d'un autre ordinateur** : avant d'ouvrir, on voit les plugins et les sorties qui manquent.
  Un plugin absent garde sa place et ses réglages, et revient dès qu'il est installé.

## Façons de faire envisagées

| | Pour | Contre |
|---|---|---|
| Le fichier projet remplace `session.json` | un seul fichier | clé USB retirée ou fichier abîmé : plus rien |
| **`session.json` garde tout, et le projet est écrit en plus** (retenu) | le travail est toujours sur l'ordinateur ; la relance après plantage ne change pas ; retour possible à une version d'avant | deux écritures |
| Une base de données de projets | recherche, historique | pas de fichier à emmener |

## Règles de sécurité des données

- Écriture à l'épreuve des coupures (fichier à côté, puis renommage), dans un fil à part : une clé USB
  lente ne retarde ni les pédales MIDI ni l'interface.
- Rack Live retient l'empreinte de ce qu'il a écrit. Un fichier modifié par quelqu'un d'autre n'est
  jamais écrasé : il est gardé à côté, « (autre version) ».
- Au lancement, si le fichier a changé ailleurs (clé USB passée par le Mac), c'est lui qui compte. Le
  travail local non enregistré, ou plus récent, est gardé à part, « (récupéré) ».
- Avant de changer de projet, celui en cours doit être à l'abri. Sinon une copie « (récupéré) » part
  dans le dossier des projets ; si même cela échoue, on ne change pas.
- **Un projet reçu n'est pas de confiance** : les chemins de plugins qu'il contient ne servent jamais.
  Rack Live ne charge que des plugins trouvés par sa propre recherche, reconnus par leur identifiant.
- Le fichier ne contient aucun dossier personnel ni nom d'ordinateur.

## Format

Première ligne : une fiche (nom, version, nombre de racks, plugins, scènes, assignations), lue seule
pour la liste. Ensuite : le contenu, en JSON. Un numéro de format plus récent est refusé avec un message.

## Hors sujet pour l'instant

Double-clic sur un `.racklive` dans l'Explorateur, historique de versions, partage en ligne.
