<!-- en: c436afc4e3787ca4 -->
# Biblioteca AAC

O overseer não contém um decodificador AAC. A licença do decodificador não é compatível com a licença GPL do driver do RTL-SDR, e o AAC pode precisar de uma licença de patente. Por isso, o decodificador é uma biblioteca separada. Nós a publicamos em um arquivo zip próprio, com os textos das licenças e o código-fonte. Cada usuário também pode compilá-la. As instruções para o usuário estão em [aac/README.md](../../../aac/README.md).

**Nunca coloque uma biblioteca AAC compilada junto com o overseer.** Ela não deve estar no repositório, no arquivo zip dos programas ou em um cache no GitHub. Somente a [compilação de teste](releases.md#a-compilação-de-teste) a publica. O Git ignora os nomes de arquivo da biblioteca.

## Partes

| Parte | Conteúdo |
|---|---|
| `aac` | O código-fonte da biblioteca, com a licença MIT. Ela tem o seu próprio workspace, por isso o programa overseer nunca contém o decodificador |
| `crates/overseer-aac-sys` | Abre o arquivo da biblioteca e chama as funções dela. É uma parte do overseer |

O decodificador é o decodificador em Rust do Android. O Cargo o baixa de um commit exato do repositório `fdk-aac` no GitHub. O nosso repositório não tem uma cópia dele.

O decodificador calcula com números de ponto flutuante de 32 bits. A biblioteca desliga a normalização de loudness, o controle de faixa dinâmica e o limitador, porque eles alteram o nível. Por isso, uma amostra pode ficar acima do fundo de escala. O loudness que o stream declara está disponível como um valor separado.

## Uso no código

1. Monte o caminho com a pasta do programa e `FILE_NAME`. Abra a biblioteca com `Library::open`. `OpenError::Missing` é uma condição normal.
2. Chame `Library::self_test` uma vez para cada arquivo novo. Ela decodifica um tom e compara o nível, a frequência e o ruído.
3. Abra um `Decoder` para cada stream. Entregue os dados a `decode` até o resultado ser `NeedData`.
4. Não meça um quadro com `replaced`. Os dados dele estavam danificados, e o decodificador calculou uma substituição.

Um arquivo de biblioteca danificado pode parar o processo inteiro. Faça os passos 1 e 2 de um arquivo novo em um processo separado.

No HE-AAC v2, o primeiro quadro pode ter o nome HE-AAC, porque o decodificador encontra os dados de estéreo mais tarde.

## Testes

O comando `cargo xtask test` usa uma biblioteca simulada sem AAC, por isso não precisa do decodificador. Ele testa uma biblioteca correta, um arquivo ausente, um arquivo danificado, uma versão incorreta e áudio incorreto.

Este comando compila a biblioteca real na pasta `target` e a testa no seu computador. Leia primeiro [aac/README.md](../../../aac/README.md):

```
cargo xtask test-aac
```

Para testar uma biblioteca já compilada, informe o caminho dela: `cargo xtask test-aac <biblioteca>`.

Os testes usam um tom que nós calculamos, em AAC-LC, HE-AAC, HE-AAC v2 e xHE-AAC. Nós fizemos esses streams com os codificadores do mesmo código-fonte da Fraunhofer. Não adicione gravações de emissoras ao repositório.

Para decodificar um arquivo com cabeçalhos ADTS ou LOAS e ver os dados e os níveis dele, use o programa de teste:

```
cargo run --release -p overseer-aac-sys --example aac-test -- <biblioteca> <arquivo>
```

## As verificações no GitHub

O job "AAC library" compila a biblioteca real com `aac/build.sh` e `aac/build.cmd`, nos mesmos sistemas dos outros testes. Depois, ele faz os testes acima. Ele é executado para uma alteração proposta que pode ter efeito na biblioteca, depois de cada merge e para cada lançamento.

A biblioteca compilada deste job deve desaparecer com o computador dele. Somente o workflow da compilação de teste pode armazenar a biblioteca, para o arquivo zip próprio dela. Estas duas verificações garantem isso:

- `cargo xtask workflows` recusa um job que tem a biblioteca real e usa uma action que pode armazenar arquivos. Somente a action de checkout é permitida nele. Em `test-build.yml`, um job desses também pode usar a action upload-artifact.
- O job "Code check and tests", que grava o cache, para com um erro se encontra um decodificador compilado nas pastas do cache.

## Altere a versão do decodificador

1. Altere o commit em `aac/Cargo.toml` e em `DESCRIPTION` em `aac/src/lib.rs`.
2. Compare o arquivo `NOTICE` com o da pasta `rust` do novo commit.
3. Execute `cargo update` na pasta `aac`. O dono do projeto deve aprovar cada crate novo. A lista está em `aac/deny.toml`.
4. Execute `cargo xtask test-aac`.

Se você alterar uma função C ou a estrutura `Frame`, aumente `INTERFACE_VERSION` em `aac/src/lib.rs` e em `crates/overseer-aac-sys/src/lib.rs`. O overseer então recusa uma biblioteca antiga com uma mensagem clara.
