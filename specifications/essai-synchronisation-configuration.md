# Essai réel de la synchronisation de la configuration

Liste de vérifications pas à pas pour l'essai réel de la phase 8 (`plan-synchronisation-configuration.md`) : deux Mac sur une même boîte de test, d'abord chez un hébergeur classique (ou un serveur Dovecot personnel), puis sur Gmail. Les tests automatiques couvrent déjà la logique contre le Dovecot de test ; cet essai vérifie ce qu'ils ne peuvent pas voir : un vrai serveur, deux vraies machines, Gmail, et l'app à l'écran.

Pour chaque étape : l'action, puis le résultat attendu (**Attendu**). Noter tout écart dans le tableau de la fin, avec l'heure, pour retrouver la ligne du journal (section 0.4).

Durée : environ deux heures pour la partie A, une heure pour la partie B (Gmail).

## 0. Préparation

### 0.1 Le matériel

- **Mac A** et **Mac B**, chacun avec la branche `config-sync-8` (ou la dernière branche de la série) récupérée et compilée.
- **Une boîte de test** chez un hébergeur classique, qui ne sert à rien d'autre : pas une vraie boîte, car l'essai crée des décisions, des tags et un dossier `nicemailer-sync`. Pour la partie B, **un compte Gmail de test** avec la validation en deux étapes et un mot de passe d'application.
- **Trois expéditeurs** qui écrivent à la boîte de test, appelés ici E1, E2 et E3 : trois autres adresses qui t'appartiennent. Chacun envoie deux mails à la boîte de test avant l'étape 1, et un troisième quand l'étape le demande.

### 0.2 Isoler l'essai de ta vraie boîte

La branche porte le schéma 26 : une base ouverte par ce noyau ne s'ouvre plus avec la version 0.3.5 publiée. L'essai ne doit donc **jamais** toucher ta vraie base ni ton vrai `accounts.toml`. Sur **chaque** Mac, dans **chaque** terminal de l'essai :

```sh
mkdir -p ~/nm-essai/data ~/nm-essai/config
export NICEMAILER_DATA_DIR=~/nm-essai/data
export NICEMAILER_CONFIG=~/nm-essai/config/config.toml
```

Trois terminaux par Mac, tous avec ces deux variables :

1. le noyau : `make core 2>&1 | tee -ia ~/nm-essai/core.log` (signé, pour que le trousseau garde le mot de passe entre deux compilations). Lancé dans un terminal, le noyau écrit son journal sur ce terminal et non dans `core.log` du dossier de données : le `tee` le garde (`-i` : il ignore le `ctrl-c` destiné au noyau, et reçoit ainsi ses dernières lignes) ;
2. l'app : `make app` (version de développement, qui parle au noyau du terminal 1) ;
3. les commandes : `alias nm=./target/release/nicemailer` (compilé par `make core`).

**Attendu** : `nm accounts` ne liste aucun compte, et l'app s'ouvre sur une boîte vide. Si tu vois tes vrais comptes ou tes vrais mails, arrête tout : les variables ne sont pas passées.

### 0.3 Des délais courts

Dans `~/nm-essai/config/config.toml` de chaque Mac :

```toml
[config_sync]
poll_interval_secs = 30
compact_max_updates = 10
```

Un autre Mac lit alors le dossier toutes les 30 s, et la compaction se déclenche dès 10 updates. L'envoi garde ses délais normaux (60 s après la dernière modification, 300 s au plus) : l'étape 3.1 les mesure. Ailleurs, `nm config-sync push` envoie tout de suite.

### 0.4 Les journaux

Dans un quatrième terminal de chaque Mac : `tail -f ~/nm-essai/core.log | grep "config sync"`. Garder la fenêtre visible pendant tout l'essai. Plus bas, « le journal » désigne ce fichier.

## Partie A : hébergeur classique

### 1. Mac A active le partage

1.1. Mac A, app : Réglages > Comptes > `+`, adresse et mot de passe de la boîte de test.
**Attendu** : sous « Sur le serveur », le bloc « Partagé avec d'autres Mac », interrupteur désactivé, nom proposé = ton nom d'utilisateur macOS.

1.2. Allumer l'interrupteur, remplacer le nom par `mac-a`, ajouter le compte.
**Attendu** : le compte s'ajoute ; le journal dit `config sync <clé>: folder … created`. Dans le webmail, un dossier `nicemailer-sync` apparaît (parfois `INBOX.nicemailer-sync`) avec **un** message `<date>_stock_mac-a`.

1.3. Ouvrir ce message dans le webmail.
**Attendu** : un court texte d'explication (anglais et français) et une pièce jointe `nicemailer-config.json`. Les décisions automatiques de l'import (correspondants acceptés) n'y sont **pas** : le stock ne contient que les rôles de dossier que tu as changés, s'il y en a.

1.4. `nm config-sync status` (ou `--json` pour tous les champs).
**Attendu** : le compte, l'auteur `mac-a`, le dossier, aucun problème, aucun autre auteur (et en `--json` : `read: true`, `outbox: 0`, `pending: 0`).

1.5. L'app ne montre pas le dossier `nicemailer-sync` (menu `;`, Réglages > Dossiers), et aucune recherche ne trouve ses messages.

### 2. Mac B rejoint la boîte partagée

2.1. Mac A, avant : décider E1 en Newsletter (`nm address <E1> newsletter`, ou depuis l'app), puis `nm config-sync push`.
**Attendu** : un message `<date>_update_mac-a` dans le dossier.

2.2. Mac B, app : ajouter la même boîte.
**Attendu** : après le test de connexion, le bloc « Partagé avec d'autres Mac » est **allumé et verrouillé** (l'interrupteur ne se coupe pas), et cite `mac-a`. Les dossiers choisis par Mac A sont proposés pour chaque rôle.

2.3. Effacer le nom proposé et cliquer Ajouter.
**Attendu** : refus sur le champ du nom (« Enter the name the other Macs will see »), rien n'est ajouté.

2.4. Nom `mac-b`, ajouter.
**Attendu** : le message de fin dit « … added, with the settings other Macs share … ». Les mails de E1 sont dans Newsletter sur Mac B, **pas** dans la Quarantine. Aucun dossier du workflow n'est créé en double sur le serveur. Aucun nouveau message `mac-b` dans le dossier (Mac B n'a rien changé).

2.5. Mac A, une minute plus tard.
**Attendu** : aucune alerte dans la barre d'état. Mac B n'a encore rien écrit, donc Mac A ne le connaît pas : l'alerte vient à l'étape 3.1.

### 3. Les décisions dans les deux sens

3.1. **Délai d'envoi.** Mac B : décider E2 en Inbox à l'heure T, ne rien toucher ensuite.
**Attendu** : le message `update_mac-b` apparaît dans le dossier vers T + 60 s ; Mac A l'applique au plus 30 s plus tard. Sur Mac A, la barre d'état annonce `mac-b` ; un clic ouvre la page du compte, et l'alerte disparaît.

3.2. **Regroupement.** Mac A : décider en moins d'une minute E3 en Paperwork, puis E2 en Banned, puis E2 en Inbox.
**Attendu** : **un seul** update `mac-a` (pas trois), envoyé environ 60 s après le dernier changement. Sur Mac B : E3 en Paperwork, E2 en Inbox.

3.3. **Aucun rangement par une décision reçue.** E3 envoie un nouveau mail, après l'étape 3.2.
**Attendu** : sur les deux Mac, il arrive directement dans Paperwork (screening local selon la décision reçue). Les anciens mails de E3 ont été déplacés **par Mac A** ; Mac B voit ces déplacements par la synchronisation des mails, sans rien déplacer lui-même (le journal de Mac B n'a pas de `move` de E3).

3.4. **Conflit.** Couper le Wi-Fi de Mac B. Décider E1 en Inbox sur Mac A, `nm config-sync push`. Une minute plus tard, décider E1 en Banned sur Mac B (hors ligne). Rallumer le Wi-Fi, `nm config-sync push` sur B, puis sur A.
**Attendu** : les deux Mac finissent avec E1 en **Banned** (le plus récent). `nm config-sync verify <clé>` sur chaque Mac : aucun écart, code de sortie 0.

3.5. **Retrait.** Mac A : retirer la décision de E3 (`nm address <E3> none`), `push`.
**Attendu** : sur Mac B, E3 n'a plus de décision, et elle ne revient pas après deux lectures.

3.6. **Annulation.** Mac B : prendre une décision sur un expéditeur, puis `z`.
**Attendu** : l'annulation part elle aussi ; Mac A finit sans la décision.

### 4. Rôles, tags, groupes, titres

4.1. Mac A : créer un tag `Essai` avec une couleur, le poser sur une conversation.
**Attendu** : sur Mac B, le tag existe avec sa couleur. La conversation porte le tag sur les deux Mac (par le mot-clé IMAP, pas par la synchronisation de la configuration).

4.2. Mac B : renommer le tag en `Essai 2`.
**Attendu** : Mac A voit `Essai 2`.

4.3. Mac A : créer un groupe `Fournisseurs`, y mettre E2.
**Attendu** : sur Mac B, le groupe existe avec E2.

4.4. Mac A : `ctrl-r` sur une conversation de E2, titre `Titre d'essai`.
**Attendu** : le panneau dit « Private title, seen by the others who share this mailbox ». Sur Mac B, la conversation affiche `Titre d'essai`. Aucun mail envoyé ou répondu ne contient ce titre (répondre à la conversation depuis Mac B : le sujet reste `Re: <sujet d'origine>`).

4.5. **Titre en attente.** Mac A : donner un titre à une conversation **reçue après** avoir coupé le Wi-Fi de Mac B. Rallumer le Wi-Fi de B.
**Attendu** : sur B, le titre s'applique une fois le mail arrivé, au plus tard après la passe suivante. Si B lit le dossier avant d'avoir le mail, `nm config-sync status` montre `pending` à 1 un court moment, puis 0.

4.6. Mac B : retirer le titre (`ctrl-r`, texte vide).
**Attendu** : il disparaît sur A et ne revient pas.

4.7. **Rôle.** Mac A : `nm account roles <clé> todo=<un autre dossier>`.
**Attendu** : Mac B prend le même dossier pour Todo.

### 5. Les auteurs

5.1. Mac A, page du compte : Refuser `mac-b`.
**Attendu** : un changement fait ensuite sur Mac B ne s'applique plus sur A ; `nm config-sync verify <clé>` sur A explique l'écart par `refused` (code 0).

5.2. Accepter `mac-b`.
**Attendu** : le dossier est relu, et le changement refusé s'applique tout de suite.

5.3. « Annuler ses modifications… » pour `mac-b`, d'abord Annuler, puis confirmer.
**Attendu** : rien ne part sur Annuler. Sur confirmation : « Changes of mac-b undone: N » ; les valeurs rétablies partent vers Mac B, qui les applique. Les mails déjà rangés ne bougent pas.

5.4. Historique (`;h`), `f` puis `o` (tous les autres Mac), puis `f` suivi du chiffre de `mac-b`.
**Attendu** : seules les modifications reçues de `mac-b`, avec son nom dans la colonne « qui ».

### 6. Compaction

6.1. Faire au moins 11 updates (sur A et B, avec un `push` après chaque décision), puisque la compaction se déclenche strictement au-delà de `compact_max_updates = 10`.
**Attendu** : dans les deux minutes qui suivent le 11ᵉ (une lecture, puis une attente au hasard d'une minute au plus), un nouveau stock remplace les anciens messages ; le dossier ne contient plus qu'un stock, et les updates écrits après lui.

6.2. `nm config-sync verify <clé>` sur les deux Mac.
**Attendu** : aucun écart.

### 7. Arrêt du noyau, horloge, dossier supprimé

7.1. **Envoi à l'arrêt.** Mac A : une décision, puis, dans les 10 s, `ctrl-c` dans le terminal de `make core`.
**Attendu** : l'arrêt prend au plus 6 s ; l'update est dans le dossier. Relancer `make core` ensuite. Si le serveur ne répond pas à temps, le journal dit `send at stop: no answer within 5 s`, et l'update part au redémarrage.

7.2. **Horloge en avance** (facultatif, touche à l'heure du Mac). Mac B : Réglages Système > Général > Date et heure, désactiver le réglage automatique, avancer de 10 min. Une décision, `push`.
**Attendu** : `nm config-sync status` sur B dit `clock_ahead`, la page du compte affiche le problème en rouge ; le message n'est pas resté dans le dossier ; Mac A n'applique rien. Remettre l'heure automatique, `push` : la décision part, le problème disparaît.

7.3. **Désactivation.** Mac B : page du compte, couper le partage, Enregistrer.
**Attendu** : B n'écrit plus rien ; ses changements suivants ne partent pas ; `accounts.toml` de B garde `config_sync_author`. Mac A continue normalement. Réactiver : B écrit un nouveau stock avec ses choix passés.

7.4. **Dossier supprimé** (à faire en dernier). Supprimer `nicemailer-sync` dans le webmail.
**Attendu** : sur les deux Mac, `folder_gone` à la lecture suivante ; ils ne recréent pas le dossier ; la page du compte affiche le problème.

## Partie B : Gmail

Refaire 1, 2, 3.1, 3.2, 4.4 et 6 avec le compte Gmail de test, puis vérifier ce qui suit.

B.1. À l'ajout du compte : le rôle « Corbeille » est bien posé sur `[Gmail]/Trash` (ou `[Gmail]/Corbeille`).
**Attendu** : sans ce rôle, la compaction ne peut pas mettre les anciens messages à la corbeille ; c'est le point à vérifier en premier.

B.2. Dans le webmail : le libellé `nicemailer-sync` existe, avec un stock et les updates.

B.3. Après la compaction (étape 6), chercher dans le webmail `in:anywhere "_update_"`.
**Attendu** : les anciens updates sont dans la **Corbeille**, plus dans le libellé ni seuls dans « Tous les messages ». Noter leur nombre et leur taille : quelques Ko chacun.

B.4. Une décision avec l'horloge juste : aucun `clock_ahead` (Gmail pose une `INTERNALDATE` correcte).

B.5. Pas de `Too many simultaneous connections` dans le journal.

## 8. Après l'essai

- Sur chaque Mac : `ctrl-c` dans le terminal du noyau, puis supprimer `~/nm-essai` ; dans le Trousseau d'accès, supprimer les éléments de mot de passe de la boîte de test.
- Supprimer le dossier `nicemailer-sync` de la boîte de test, et le mot de passe d'application Gmail.
- Ne rien copier de ces boîtes dans le dépôt : les rapports d'écart se rédigent avec des adresses inventées.

## Résultats

| Étape | Serveur | Résultat (ok / écart) | Heure | Observation |
| --- | --- | --- | --- | --- |
| 1.1 | | | | |
| … | | | | |
