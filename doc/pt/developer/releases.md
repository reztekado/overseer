<!-- en: 948cdd93347f26f0 -->
# Branches e lançamentos

Esta página contém as regras para os branches. Ainda não há um lançamento final do overseer. Os passos para publicar os arquivos dele virão com o primeiro. Há somente a [compilação de teste](#a-compilação-de-teste).

## Mantenha poucos branches

- Somente `main` e `release` são permanentes.
- Cada outro branch é para um pull request aberto, e um pull request tem um só assunto.
- Dê ao branch um nome que mostre o assunto, por exemplo `sound-card-interface`. Um branch criado por uma ferramenta automática pode ter outro nome, mas o pull request dele deve ter um título claro.
- Apague o branch depois do merge, ou quando fechar o pull request dele. O GitHub guarda o pull request e os commits, e o botão "Restore branch" traz o branch de volta.

A configuração "Automatically delete head branches" do repositório está ativa, por isso o GitHub apaga o branch depois do merge. Ela não apaga o branch de um pull request fechado sem merge.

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

## A compilação de teste

Depois de cada merge em `main`, se todas as verificações passarem, o workflow `.github/workflows/test-build.yml` gera os arquivos para testes feitos por pessoas. Ele os publica no lançamento [Test build](https://github.com/reztekado/overseer/releases/tag/test). As instruções para o usuário estão em [Programas de teste](../user/test-programs.md).

- Há somente uma compilação de teste. Cada nova substitui a antiga e move a tag `test`. Os nomes dos arquivos não mudam.
- Se `main` tem um commit mais novo no fim de uma execução, ela não publica nada. A execução do commit mais novo faz isso.
- Ela contém o `overseer` e todos os programas das pastas `examples`. Um programa novo entra nela automaticamente. Adicione-o às instruções para o usuário.
- A biblioteca AAC tem o seu próprio arquivo zip. Ela nunca deve estar no arquivo zip dos programas, porque a licença dela não é compatível com a GPL. Veja [Biblioteca AAC](aac.md).
- O workflow nunca usa um cache. Ele compila na versão mais antiga do Fedora com suporte e depois inicia os programas dos mesmos arquivos zip em cada sistema.
- Cada arquivo zip contém os textos das licenças das suas partes. Se um crate não tem um texto de licença, o workflow para com um erro.
- Um pull request gera esses arquivos somente se alterar o workflow ou `xtask/src/package.rs`, e não os publica. Por isso, um erro que ocorre somente nos programas finais aparece depois do merge.

Se você ativar "immutable releases" nas configurações do repositório, o GitHub não permite substituir a compilação de teste.

Para gerar as mesmas pastas no seu computador, use estes comandos:

```
cargo xtask package <pasta>
cargo xtask package-aac <arquivo da biblioteca> <pasta>
```

## Proteja os branches permanentes

Cada branch permanente tem um conjunto de regras no site do GitHub, em "Settings", "Rulesets". O dono do projeto o cria uma vez:

| Configuração | `main` | `release` |
|---|---|---|
| Enforcement status | Active | Active |
| Branch de destino | `main` | `release` |
| Restrict deletions | Sim | Sim |
| Block force pushes | Sim | Sim |
| Require a pull request before merging | Sim, com 0 aprovações | Sim, com 0 aprovações |
| Tipo de merge permitido | Squash | Merge |
| Require status checks to pass | `All checks` | `All checks` |
| Require branches to be up to date before merging | Não | Não |

- O número de aprovações é 0, porque o dono não pode aprovar o próprio pull request.
- `All checks` é um job do workflow que espera todos os outros jobs. Ele passa somente se todos passarem. Assim, as regras continuam corretas quando a lista de versões do Fedora ou do Windows muda.
- Para `release`, a opção "up to date" pede o merge de `release` em `main`, por isso deve ficar desativada. Para `main`, a execução depois de cada merge encontra duas alterações que não funcionam juntas.
