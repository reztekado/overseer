<!-- en: 3b688a72574fed3c -->
# Streams da internet

O overseer lê estações de servidores Icecast, Shoutcast e semelhantes. O HLS ainda não é aceito: o overseer reconhece um endereço HLS e informa isso.

## Partes

| Parte | Conteúdo |
|---|---|
| `crates/overseer-net` | Faz as conexões: nomes, TCP, criptografia, proxy e HTTP. Somente este crate contém código async |
| `stream::Reader` | Uma thread que lê uma estação e faz uma nova conexão depois de uma falha |
| `stream::Decoder` | Encontra o formato dos dados e entrega amostras |
| `stream::Delivery` | Compara o áudio que chegou com o tempo que passou |

As três últimas partes estão em `crates/overseer-input/src/stream.rs`.

## Uso no código

1. Abra um `Reader` para cada estação e chame `next` na thread que mede.
2. Em `Connected`, chame `Decoder::connected`.
3. Em `Data`, chame `Decoder::decode`. Ele informa o formato e depois entrega as amostras. Streams FLAC e Opus contêm os títulos nos dados de áudio, e o decodificador também os entrega.
4. Não meça amostras com uma `interruption`. Antes das próximas amostras corretas, chame `restart` do medidor.
5. Se a taxa de amostragem, o número de canais ou o codec mudar, inicie um novo medidor.
6. Em `NotDecoded`, os resultados de áudio são "Não medido", e nunca Aprovado.

Para parar, descarte o `Reader`. Ele encerra a conexão imediatamente.

## Conexões

O endereço pode ser o do stream ou o de uma playlist M3U ou PLS. O overseer tenta os endereços de uma playlist na sequência deles. `Connection` mostra todos os passos, a duração de cada um e o que o servidor informa sobre a estação.

| Limite | Valor |
|---|---|
| Busca do nome | 5 s |
| Conexão TCP, criptografia: cada uma | 10 s |
| Sem resposta ou sem dados | 10 s |
| Redirecionamentos de um endereço | 10 |
| Endereços em uma playlist, e pedidos em uma tentativa | 20 |
| Playlist que contém uma playlist | 3 passos |
| Tamanho de uma playlist, e tamanho dos cabeçalhos | 64 kB |
| Primeira conexão | 30 s, e depois o leitor para |

Depois de uma falha, as próximas tentativas começam após 1, 2, 4, 8, 16 e depois a cada 30 s. Depois da primeira conexão, o leitor continua sem fim.

Os servidores Shoutcast antigos começam a resposta com `ICY 200 OK`. O `overseer-net` troca esses bytes por HTTP comum.

O overseer usa os certificados do sistema operacional. Um certificado incorreto é uma falha. `Settings::certificates` pode adicionar mais certificados.

## Títulos das músicas

O overseer pede os títulos com o cabeçalho `Icy-MetaData: 1`. O servidor então coloca um bloco de texto depois de cada `icy-metaint` bytes de áudio. O `Reader` remove esses blocos, porque eles danificam o áudio. Se `icy-metaint` não for um número correto, o overseer não usa a conexão.

Não há uma norma para esses títulos. Um título pode conter o caractere `'` sem uma marca, por isso um valor só termina em `';` antes de outro nome ou antes do fim. O texto é UTF-8 ou Latin-1, e o servidor não informa qual deles. O overseer usa UTF-8 se ele for válido. Os caracteres de controle viram espaços, porque poderiam enviar comandos ao terminal.

## Formatos

O formato vem dos dados. `Format::agrees_with` compara o formato com o tipo que o servidor declara.

| Formato | Resultado |
|---|---|
| MP3 | Medido. Consulte [Decodificador MP3](mp3.md) |
| AAC e HE-AAC com cabeçalhos ADTS ou LOAS | Medido, se o usuário tiver a [Biblioteca AAC](aac.md) |
| FLAC, com e sem Ogg | Medido. Consulte [Decodificadores FLAC e Opus](flac-opus.md) |
| Opus em Ogg | Medido. Consulte [Decodificadores FLAC e Opus](flac-opus.md) |
| MPEG layer II, WebM, MP4, e Ogg com Vorbis | Reconhecido, mas ainda não aceito |

## Perdas

Nenhuma perda fica escondida:

- Depois de cada nova conexão, as primeiras amostras têm a interrupção `Lost`, ou `NewFormat` se o formato mudou.
- `without_data` é o tempo sem dados antes de uma nova conexão. Não é a quantidade de áudio que falta. Muitos servidores enviam primeiro alguns segundos do passado, e assim uma parte do áudio também pode vir duas vezes.
- Se o programa for lento demais, a fila fica cheia. O leitor então espera, e o servidor guarda os dados. Não faltam dados, e o evento `Waited` mostra o tempo. Se isso demorar demais, o servidor encerra a conexão, e isso é uma falha comum.
- A biblioteca AAC ignora dados incorretos e não informa isso. Por isso, o próprio overseer examina os cabeçalhos dos quadros AAC. O cabeçalho do próximo quadro deve vir diretamente depois de cada quadro.

Se um servidor remover um quadro AAC inteiro do stream, o overseer não consegue descobrir, porque os quadros não têm números.

### Início do AAC

Os primeiros quadros AAC depois de uma interrupção não estão corretos. Em 2027-01-02, iniciamos o decodificador em posições diferentes de streams reais e comparamos as amostras com as de um decodificador que começou antes:

| Stream | Inícios | Resultado |
|---|---|---|
| AAC-LC, 2 estações | 80 | Dois quadros estão incorretos. Os próximos estão corretos |
| HE-AAC v2, 1 estação | 40 | Os dados da imagem estéreo vieram depois de 10 quadros ou menos, e as amostras ficaram corretas até 4 quadros depois |

O overseer não mede os primeiros 3 quadros do AAC-LC nem os primeiros 24 quadros do HE-AAC (aproximadamente 1 s). No HE-AAC, permanece uma pequena diferença de aproximadamente -30 a -50 dB, porque o decodificador substitui uma parte do sinal por ruído.

## Velocidade do servidor

Um reprodutor espera algum tempo e depois começa a tocar. `Delivery::necessary_wait` é o tempo que ele deve esperar depois dos primeiros dados, para não parar mais tarde. `ahead` é a diferença entre o áudio e o tempo. Se ela sempre diminuir, o servidor é lento demais.

## Segurança

Todos os dados vêm de outro computador, por isso não confie neles. Mantenha um limite para cada tamanho e cada tempo. Mostre um texto somente depois de `clean_text`.

Um endereço com nome de usuário é recusado, e ainda não há função para senhas. Um servidor pode enviar o overseer para qualquer endereço `http` ou `https`, também para um da rede local. O overseer envia somente um pedido sem dados secretos e mostra o endereço.

## Testes

Os testes usam servidores simulados no mesmo computador. Eles testam conexões perdidas, silêncio, playlists, servidores antigos, redirecionamentos, páginas incorretas, certificados, um proxy e um programa lento demais. `cargo xtask test-aac` também testa os streams com a biblioteca AAC real.

Para ler uma estação real, use este comando:

```
cargo run --release -p overseer-input --example stream-test -- <endereço> [--time <segundos>] [--aac <biblioteca>] [--proxy <endereço>]
```

Ele mostra a conexão, os títulos, as falhas e o loudness. Não adicione gravações de estações reais ao repositório.

Em 2027-01-02, lemos 8 streams de 6 estações com este programa, por meio de um proxy: MP3 em 24, 44,1 e 48 kHz, AAC-LC, HE-AAC v2 e FLAC. Em 34 s de uma estação MP3, o loudness integrado e o true peak concordam com o FFmpeg em até 0,1 dB. Depois da adição do FLAC e do Opus, lemos 9 streams de 7 estações: 3 com Opus, 5 com FLAC em Ogg e 1 com FLAC sem contêiner.

Estes testes ainda não foram feitos: um servidor Shoutcast antigo real, xHE-AAC em um stream, operação por muitas horas e um Raspberry Pi.
