<!-- en: 0587558fb1e6a41a -->
# Guia do desenvolvedor

## Prepare o seu computador

1. Instale o Git, o rustup e um compilador C:
   - No Fedora, use `sudo dnf install git gcc rustup pipewire-devel pipewire-jack-audio-connection-kit-devel` e depois `rustup-init`. Abra um novo terminal após este passo.
   - No Windows, instale o Git, o [rustup](https://rustup.rs/) e as ferramentas de compilação C++ que o rustup recomenda.
2. Obtenha o repositório e abra um terminal na pasta principal.
3. Instale a versão correta do Rust. O número dela está no arquivo `rust-toolchain.toml`:

   ```
   rustup toolchain install
   ```

4. Instale o cargo-deny. Use a versão indicada em `.github/workflows/check.yml`:

   ```
   cargo install --locked cargo-deny@0.22.3
   ```

Para iniciar o programa, use `cargo run`. Para dar um comando a ele, escreva-o depois de dois hífens, por exemplo `cargo run -- measure sim:tone --time 10s`.

## Faça as verificações

Antes de propor uma alteração, faça todas as verificações:

```
cargo xtask check
```

As mesmas verificações são feitas no GitHub para cada alteração proposta. A verificação do código e os testes são feitos no Fedora 44, no Fedora 45 e no Windows. Se você alterar somente documentos, o GitHub não compila o programa.

Os sistemas previstos são o Windows 10, o Windows 11 e as duas últimas versões do Fedora com suporte. Para Windows em x64, o GitHub tem somente o Windows Server. Por isso, as verificações são feitas no Windows Server 2022 e 2025, e não são um teste no Windows 10 ou no Windows 11. Antes de um lançamento, teste o programa nesses dois sistemas.

As arquiteturas previstas são x86_64 e aarch64 (ARM de 64 bits). As verificações no Fedora são feitas nas duas. O processador previsto mais lento é o Cortex-A53 do Raspberry Pi 3, que tem somente as instruções ARMv8.0. Não use uma opção do compilador que precise de um processador mais novo.

Você também pode fazer uma verificação de cada vez:

| Comando | Tarefa |
|---|---|
| `cargo xtask format` | Confirma que o código tem o formato padrão. Para corrigir o formato, use `cargo fmt --all` |
| `cargo xtask lint` | Faz a verificação rigorosa do código. Cada aviso do Clippy é um erro |
| `cargo xtask test` | Faz os testes |
| `cargo xtask test-pipewire` | Testa a conexão com o PipeWire no Linux. Consulte [Placas de som](sound-cards.md). Não faz parte do `cargo xtask check` |
| `cargo xtask test-jack` | Testa a conexão com o JACK da mesma maneira |
| `cargo xtask test-alsa` | Testa a conexão com o ALSA da mesma maneira |
| `cargo xtask test-aac` | Compila e testa a biblioteca AAC separada. Consulte [Biblioteca AAC](aac.md). Não faz parte do `cargo xtask check` |
| `cargo xtask docs` | Compara os documentos em inglês e em português |
| `cargo xtask workflows` | Confirma que o GitHub não pode guardar uma biblioteca AAC compilada |
| `cargo xtask crates` | Verifica os crates, as licenças deles e os problemas de segurança conhecidos |

## Pastas

| Pasta | Conteúdo |
|---|---|
| `crates/overseer` | O programa: linha de comando, arquivo de configuração, logs, inicialização e parada. Consulte [Programa principal](core.md) |
| `crates/overseer-cpu` | Seleciona as melhores instruções do processador quando o programa inicia |
| `crates/overseer-dsp` | Filtros, espectro e reamostragem |
| `crates/overseer-audio` | Loudness, true peak, níveis, estéreo e espectro. Consulte [Medições de áudio](audio-measurements.md), [Clareza da fala](speech-clarity.md) e [Punch](punch.md) |
| `crates/overseer-fm` | MPX, piloto, estéreo e RDS. Consulte [Sintonizador FM](fm-tuner.md), [Modulação FM](fm-modulation.md), [Decodificador estéreo](fm-stereo.md), [Receptor de RDS](rds.md), [Canais secundários](secondary-channels.md) e [Recepção por vários caminhos](multipath.md) |
| `crates/overseer-rules` | Os limites, e a comparação das medições com eles. Consulte [Limites de FM](fm-limits.md) |
| `crates/overseer-input` | Streams, arquivos e receptores. Consulte [Streams da internet](streams.md), [Decodificador MP3](mp3.md) e [Decodificadores FLAC e Opus](flac-opus.md) |
| `crates/overseer-net` | Conexões de rede. Consulte [Streams da internet](streams.md) |
| `crates/overseer-sound` | Placas de som. Consulte [Placas de som](sound-cards.md) |
| `crates/overseer-report` | Relatórios em JSON e PDF |
| `crates/overseer-server` | Página web e alarmes |
| `crates/overseer-sim` | Sinais de teste com valores conhecidos |
| `crates/*-sys` | Um crate para cada biblioteca C |
| `rules` | Os limites, um arquivo para cada norma e edição |
| `native` | Versão, soma de verificação e opções de cada biblioteca C |
| `aac` | O código-fonte da biblioteca AAC separada, com a sua própria licença. Consulte [Biblioteca AAC](aac.md) |
| `speech` | As redes treinadas do medidor de fala, com as suas próprias licenças. Consulte [Clareza da fala](speech-clarity.md) |
| `web` | Arquivos da página web |
| `doc/en`, `doc/pt` | Os documentos em inglês e em português |
| `xtask` | A ferramenta de compilação |
| `restricted` | Os arquivos do logotipo, que têm uma licença diferente |

## Regras para o código

- O programa usa as medições. As medições não podem usar o programa, o servidor ou a página web.
- Somente o `overseer-cpu` e os crates com nome terminado em `-sys` podem conter código `unsafe`. O compilador recusa esse código em todos os outros crates.
- No `overseer-cpu`, o código `unsafe` serve somente para selecionar as instruções do processador. Cada uso deve ter `#[expect(unsafe_code)]` e um comentário `SAFETY`. As medições não podem estar nesse crate.
- Somente o `overseer-net` e o `overseer-server` podem conter código async. As medições nunca esperam pela rede.
- O programa deve compilar sem a pasta `restricted`.
- Cada arquivo de código começa com a linha `// SPDX-License-Identifier: AGPL-3.0-only`.

## Receptores

Um receptor implementa o trait `Receiver` em `crates/overseer-input/src/receiver.rs`. Os documentos no código descrevem cada função. Obedeça a estas regras, porque a exatidão das medições depende delas:

- Retorne a frequência, a taxa de amostragem e o ganho que o receptor realmente usa, e não os valores que o programa pediu.
- Não altere as amostras. Entregue-as no formato do conversor.
- Nunca esconda uma perda. O `BlockWriter` conta as amostras que não pode colocar na fila. Se o driver perder amostras, chame `lose` antes de escrever o próximo bloco. Se você não souber quantas amostras faltam, use `Gap::Unknown`.
- Não corrija o erro do cristal no driver. As medições usam `Settings::corrected`.

O `RecordedReceiver` lê um arquivo com amostras de 8 bits ou um sinal calculado. O `overseer_sim::radio` calcula estações FM com valores conhecidos. Use sinais calculados nos testes. Não adicione gravações de estações reais ao repositório.

O `RtlSdrReceiver` usa os dongles RTL-SDR. Os testes usam um dongle simulado, com o recurso `simulated` do Cargo. O `cargo xtask test` ativa esse recurso. Para fazer um teste com um dongle real, use este comando com a frequência de uma estação forte em MHz:

```
cargo run --release -p overseer-input --example rtlsdr_test -- 104.5
```

No Windows, o dongle deve ter o driver USB WinUSB. Cada usuário instala esse driver com a ferramenta Zadig.

O primeiro estágio do receptor FM é o `overseer_dsp::decimate`. Ele seleciona a estação e divide a taxa de amostragem por 5. O `overseer_dsp::converter` mede o nível e a sobrecarga do conversor de 8 bits. Depois de uma lacuna, chame `restart` antes de processar o próximo bloco. O [Sintonizador FM](fm-tuner.md) descreve o próximo estágio.

## Código rápido

1. Escreva primeiro uma versão de referência simples e correta para os testes.
2. Para usar as melhores instruções do processador, implemente o `overseer_cpu::Kernel` e inicie-o com `Instructions::best()`. Escreva `#[inline(always)]` antes de `run` e antes das funções que ela chama nos seus laços.
3. Compare em um teste os resultados de todas as `Instructions::available()`. Eles devem ser iguais em cada bit.
4. Nos processadores x86, o programa pode usar a versão básica (SSE2), AVX, AVX2 ou AVX-512. Meça cada versão. Defina `Kernel::AVX` e `Kernel::AVX512` para que o cálculo use somente uma versão mais rápida. O AVX-512 nem sempre é mais rápido: por exemplo, o espectro usa AVX2.

A versão AVX-512 funciona em processadores que também têm VBMI2 (Intel Ice Lake ou AMD Zen 4, e posteriores). Os primeiros processadores com AVX-512 reduzem a frequência do clock para as instruções largas, por isso usam AVX2. Nenhuma versão usa as instruções FMA, porque elas arredondam de forma diferente.

## Bibliotecas C

O código-fonte de cada biblioteca C está na pasta `vendor` do seu crate `-sys`, sem alterações. A pasta `native` contém as versões, as somas de verificação e as opções, e os passos para mudar uma versão. As verificações no GitHub recusam um arquivo alterado. Se uma biblioteca precisar de um comportamento diferente, escreva um adaptador fora da pasta `vendor`.

## Adicione um crate

O dono do projeto deve aprovar cada crate de terceiros antes do uso. Esta regra também se aplica aos crates que ele traz.

1. Encontre a versão mais recente do crate, a licença dele e todos os crates que ele traz.
2. Peça a aprovação do dono do projeto.
3. Depois da aprovação, adicione o crate a `[workspace.dependencies]` no arquivo `Cargo.toml`.
4. Adicione os nomes aprovados à lista em `deny.toml`. Se necessário, adicione a licença. Ela deve ser compatível com a AGPL-3.0-only.

Para um novo crate do overseer, adicione o nome dele a `deny.toml`. Se ele não for um crate `-sys`, o `Cargo.toml` dele deve conter `[lints]` com `workspace = true`.

## Altere as versões das ferramentas

- **Rust:** altere `rust-toolchain.toml`, e `rust-version` em `Cargo.toml`.
- **cargo-deny:** altere a versão e a soma de verificação em `.github/workflows/check.yml`, e a versão neste guia.
- **Fedora:** altere as versões em `.github/workflows/check.yml` quando o projeto Fedora lançar uma versão ou encerrar o suporte de outra. As verificações no Linux são feitas nas imagens de contêiner oficiais do Fedora. O Ubuntu é somente o hospedeiro desses contêineres.
- **GitHub actions:** altere o commit e o comentário com a versão em `.github/workflows/check.yml`. O commit é exato, mas a tag de uma versão pode mudar. O dono do projeto deve aprovar cada nova versão.

## O cache no GitHub

As verificações guardam crates compilados em um cache. Um cache antigo nunca pode alterar um resultado. Por isso, siga estas regras:

- O cache contém somente crates de terceiros. Os nossos crates são sempre compilados de novo. O Cargo compara as datas dos arquivos e, com um cache antigo, pode não perceber uma alteração no nosso código.
- A chave contém o sistema, o tipo de processador, as versões do Rust e do compilador C, o `Cargo.lock`, todos os arquivos `Cargo.toml`, as configurações do Cargo, a pasta `native` e o workflow. Se um deles mudar, as verificações não usam o cache antigo.
- Não adicione `restore-keys`. Eles permitem um cache antigo com uma chave diferente, e os arquivos antigos se acumulam.
- Somente o branch main grava o cache.
- Os pacotes do Fedora e a lista de problemas de segurança do cargo-deny nunca ficam no cache. Cada execução obtém esses dados de novo.
- Uma biblioteca C compilada deve ter um cache próprio, com uma chave que contém a versão, a soma de verificação, as opções e a versão do compilador.
- A compilação de um lançamento não pode usar um cache.

O GitHub apaga um cache que nenhuma execução usou por 7 dias.

## Altere os documentos

O inglês é o idioma principal. Cada página em `doc/en` tem uma página com o mesmo caminho em `doc/pt`. A primeira linha da página em português contém uma soma de verificação da página em inglês.

1. Altere a página em inglês.
2. Faça a mesma alteração na página em português.
3. Registre que as páginas em português estão atualizadas:

   ```
   cargo xtask docs --accept
   ```

Se você não escreve em português, não faça os passos 2 e 3. A verificação então mostra a página como desatualizada, mas não impede a alteração. Antes de um lançamento, todas as páginas devem estar atualizadas, e `cargo xtask docs --strict` garante isso.
