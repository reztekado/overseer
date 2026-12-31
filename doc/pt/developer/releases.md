<!-- en: 206fbc10ed72382d -->
# Branches e lançamentos

Esta página contém as regras para os branches. Ainda não há um lançamento do overseer. Os passos para publicar os arquivos virão com o primeiro lançamento.

## Mantenha poucos branches

- Somente `main` e `release` são permanentes.
- Cada outro branch é para um pull request aberto, e um pull request tem um só assunto.
- Dê ao branch um nome que mostre o assunto, por exemplo `sound-card-interface`. Um branch criado por uma ferramenta automática pode ter outro nome, mas o pull request dele deve ter um título claro.
- Apague o branch depois do merge, ou quando fechar o pull request dele. O GitHub guarda o pull request e os commits, e o botão "Restore branch" traz o branch de volta.

O GitHub pode apagar cada branch automaticamente depois de um merge. O dono do projeto configura isso uma vez, no site do GitHub: abra o repositório, selecione "Settings", vá até "Pull Requests" na página "General" e selecione "Automatically delete head branches". Essa configuração não apaga o branch de um pull request fechado sem merge.

## Os dois branches permanentes

| Branch | Uso | Cache |
|---|---|---|
| `main` | O trabalho diário. Cada alteração entra primeiro neste branch | Grava o cache, e os pull requests leem esse cache |
| `release` | Somente o código dos lançamentos | Nunca lê nem grava um cache |

Uma execução no branch `release` sempre começa do zero. Ela obtém de novo os pacotes do Fedora, o Rust e os crates, compila tudo, faz todas as verificações e gera o programa final.

## Leve o código de main para release

Somente o dono do projeto faz estes passos, no site do GitHub:

1. Confirme que todas as verificações em `main` passaram.
2. Abra um pull request com `release` como base e `main` como branch de comparação.
3. Espere até que todas as verificações passem. Para este branch, uma página em português desatualizada é um erro, e uma alteração somente de documentos também compila o programa.
4. Selecione "Create a merge commit". Não selecione "Squash and merge" nem "Rebase and merge", porque os dois branches ficariam com históricos diferentes.
5. Espere até que a execução em `release` passe. As verificações do pull request podem usar o cache de `main`, por isso somente esta execução mostra que o lançamento está correto.

Não altere o código diretamente em `release`. Corrija o erro primeiro em `main` e depois repita estes passos.

## Os arquivos publicados

Os arquivos publicados devem ser os mesmos que passaram nos testes da execução em `release`. Não os compile de novo para a publicação.

## Proteja o branch release

Estas configurações evitam uma alteração acidental. O dono do projeto faz isso uma vez, no site do GitHub:

1. Abra o repositório e selecione "Settings", "Rulesets", "New ruleset", "New branch ruleset".
2. Dê o nome `release` e defina o "enforcement status" como "Active".
3. Em "Target branches", adicione um alvo com o padrão `release`.
4. Mantenha "Restrict deletions" e "Block force pushes" selecionados.
5. Selecione "Require a pull request before merging" e permita somente o tipo de merge "Merge". Mantenha o número de aprovações em 0, porque o dono não pode aprovar o próprio pull request.
6. Selecione "Require status checks to pass" e adicione todas as verificações do workflow. Não selecione "Require branches to be up to date before merging", porque essa opção pede o merge de `release` em `main`.
7. Selecione "Create".
