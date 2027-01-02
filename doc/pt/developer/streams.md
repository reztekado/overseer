<!-- en: 36d935791e38cf71 -->
# Streams da internet

O overseer lê estações de servidores Icecast, Shoutcast e semelhantes, e estações que usam HLS.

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
3. Em `Segment`, chame `Decoder::segment`. Somente o HLS tem esse evento.
4. Em `Data`, chame `Decoder::decode`. Ele informa o formato e depois entrega as amostras. Streams FLAC e Opus contêm os títulos nos dados de áudio, e o decodificador também os entrega.
5. Não meça amostras com uma `interruption`. Antes das próximas amostras corretas, chame `restart` do medidor.
6. Se a taxa de amostragem, o número de canais ou o codec mudar, inicie um novo medidor.
7. Em `NotDecoded`, os resultados de áudio são "Não medido", e nunca Aprovado.
8. No fim de uma gravação HLS (`Fault::Ended`), chame `Decoder::finish`, que entrega o último quadro.

Para parar, descarte o `Reader`. Ele encerra a conexão imediatamente.

## Conexões

O endereço pode ser o do stream, o de uma playlist HLS ou o de uma playlist M3U ou PLS. O overseer tenta os endereços de uma playlist na sequência deles. `Connection` mostra todos os passos, a duração de cada um e o que o servidor informa sobre a estação.

| Limite | Valor |
|---|---|
| Busca do nome | 5 s |
| Conexão TCP, criptografia: cada uma | 10 s |
| Sem resposta ou sem dados | 10 s |
| Redirecionamentos de um endereço | 10 |
| Endereços em uma playlist, e pedidos em uma tentativa | 20 |
| Playlist que contém uma playlist | 3 passos |
| Tamanho de uma playlist, e tamanho dos cabeçalhos | 64 kB |
| Tamanho de uma playlist HLS | 8 MB |
| Primeira conexão | 30 s, e depois o leitor para |

Depois de uma falha, as próximas tentativas começam após 1, 2, 4, 8, 16 e depois a cada 30 s. Depois da primeira conexão, o leitor continua sem fim.

Os servidores Shoutcast antigos começam a resposta com `ICY 200 OK`. O `overseer-net` troca esses bytes por HTTP comum.

O overseer usa os certificados do sistema operacional. Um certificado incorreto é uma falha. `Settings::certificates` pode adicionar mais certificados.

## HLS

Uma estação HLS não tem um stream sem fim. Ela fornece muitos arquivos curtos, os segmentos, e uma playlist com os endereços deles. A playlist muda quando há novos segmentos. O overseer obedece à RFC 8216 (agosto de 2017), que é a edição em vigor. A segunda edição é somente um rascunho. O overseer ignora as novas tags dela, por exemplo as de baixo atraso, e lê essas estações com o atraso comum.

| Parte | Conteúdo |
|---|---|
| `stream/hls.rs` | Lê as playlists |
| `stream/segments.rs` | Carrega as playlists e os segmentos, e informa os problemas deles |
| `stream/ts.rs` | Encontra o áudio em MPEG-TS |
| `stream/mp4.rs` | Encontra o áudio em MP4 fragmentado |
| `stream/container.rs` | Compara os tempos em MPEG-TS e MP4 com o áudio |
| `stream/id3.rs` | Lê os títulos e os tempos em tags ID3 |

### Variantes

Muitas estações têm variantes com taxas de bits diferentes. `Connection::hls` mostra todas elas e a variante que o overseer lê. Sem uma seleção do usuário, o overseer usa a maior taxa de bits que não passa de `Settings::largest_bit_rate`, e não muda de variante depois. Se houver uma variante sem vídeo, ou com áudio separado, o overseer não carrega vídeo. Ele só usa AC-3 e E-AC-3 se não houver outro codec, porque não consegue decodificá-los.

Se mais de uma variante tiver a mesma taxa de bits e os mesmos codecs, geralmente elas são o mesmo áudio em servidores diferentes. O overseer tenta essas variantes na sequência delas.

O usuário pode selecionar a variante:

1. `variants` pede à estação as suas versões de áudio. Cada uma mostra a taxa de bits e os codecs, e também o nome, o idioma e o número de canais se a estação tiver áudio separado. A lista fica vazia se o endereço der apenas um stream.
2. O programa coloca a `Variant` selecionada em `Settings::variant` e abre um `Reader`.

Assim, o overseer nunca usa outra versão. Os endereços em uma playlist podem mudar; por isso, depois de uma nova conexão, o overseer procura os mesmos valores declarados e, depois, o mesmo endereço. Se a estação não tiver mais essa versão, a falha é `NoVariant`, e o overseer tenta de novo. Para mudar de versão, abra um novo `Reader` e comece uma nova medição.

Uma variante pode ter mais de um áudio separado, por exemplo em dois idiomas. Todos eles estão na lista. Sem uma seleção, o overseer usa o que a estação prefere. Se muitas variantes com vídeo usarem o mesmo áudio, a lista o mostra uma vez, com a menor taxa de bits.

### Segmentos

- Em um stream ao vivo, o primeiro segmento começa três durações-alvo antes do fim da playlist, ou mais.
- Se uma playlist mudou, o overseer a carrega de novo depois de uma duração-alvo. Se não mudou, ele a carrega de novo depois da metade desse tempo.
- Se um segmento tiver um erro, o overseer tenta de novo depois de 1 s, e em seguida depois de 2 s. A próxima tentativa continua no byte em que a última parou. Assim, não faltam dados se ela tiver sucesso.
- Se a playlist já tiver um fim quando o overseer a encontra, ela é uma gravação. O overseer a lê uma vez desde o início, na velocidade que o programa permite, e para.

`Problem` mostra cada uma destas condições, e a conexão continua:

| Problema | Significado |
|---|---|
| `Segment` | Um segmento não foi carregado. `again` é falso depois da última tentativa, e então falta o segmento |
| `Missed` | Alguns segmentos saíram da playlist antes que o overseer os carregasse |
| `Playlist` | A playlist não foi carregada. O overseer tenta de novo |
| `Late` | Não houve um novo segmento por mais de 1,5 duração-alvo. A RFC 8216 não permite isso |

A conexão termina se não houver um novo segmento por três durações-alvo e por no mínimo 10 s, ou se a nova playlist não continuar a antiga. O overseer então recomeça do primeiro endereço, porque alguns endereços só são corretos por um tempo limitado.

`Segment::too_long` mostra um segmento com duração declarada acima da duração-alvo. Isso também é um erro da estação.

### Limites

- Streams criptografados não são aceitos.
- Uma variável em um endereço (`EXT-X-DEFINE`) não é aceita, porque ela só existe no rascunho.
- Cada pedido faz uma nova conexão, para que os tempos de cada segmento mostrem todos os passos.
- `Missed` também pode ocorrer porque o programa ou a rede é lenta demais.

## Títulos das músicas

No HLS, os títulos estão em tags ID3. O `Reader` entrega os que estão no início de um segmento, e o `Decoder` entrega os que estão em MPEG-TS e MP4. Algumas estações colocam um texto na playlist, e `Segment::title` o mostra sem mudanças.

Ao Icecast e ao Shoutcast, o overseer pede os títulos com o cabeçalho `Icy-MetaData: 1`. O servidor então coloca um bloco de texto depois de cada `icy-metaint` bytes de áudio. O `Reader` remove esses blocos, porque eles danificam o áudio. Se `icy-metaint` não for um número correto, o overseer não usa a conexão.

Não há uma norma para os títulos do Icecast e do Shoutcast. Um título pode conter o caractere `'` sem uma marca, por isso um valor só termina em `';` antes de outro nome ou antes do fim. O texto é UTF-8 ou Latin-1, e o servidor não informa qual deles. O overseer usa UTF-8 se ele for válido. Os caracteres de controle viram espaços, porque poderiam enviar comandos ao terminal.

## Formatos

O formato vem dos dados. `Format::agrees_with` compara o formato com o tipo que o servidor declara.

| Formato | Resultado |
|---|---|
| MP3 | Medido. Consulte [Decodificador MP3](mp3.md) |
| AAC e HE-AAC com cabeçalhos ADTS ou LOAS | Medido, se o usuário tiver a [Biblioteca AAC](aac.md) |
| FLAC, com e sem Ogg | Medido. Consulte [Decodificadores FLAC e Opus](flac-opus.md) |
| Opus em Ogg | Medido. Consulte [Decodificadores FLAC e Opus](flac-opus.md) |
| MPEG-TS e MP4 fragmentado | O áudio neles é medido, se tiver um codec desta tabela. O MP4 pode conter AAC, MP3, FLAC e Opus, e o MPEG-TS pode conter AAC e MP3 |
| MPEG layer II, WebM, MP4 sem fragmentos, e Ogg com Vorbis | Reconhecido, mas ainda não aceito |

Em MPEG-TS, o decodificador informa primeiro o formato do contêiner e depois o do áudio. Compare somente o primeiro com o tipo que o servidor declara.

## Perdas

Nenhuma perda fica escondida:

- Depois de cada nova conexão, as primeiras amostras têm a interrupção `Lost`, ou `NewFormat` se o formato mudou.
- `without_data` é o tempo sem dados antes de uma nova conexão. Não é a quantidade de áudio que falta. Muitos servidores enviam primeiro alguns segundos do passado, e assim uma parte do áudio também pode vir duas vezes.
- Se o programa for lento demais, a fila fica cheia. O leitor então espera, e o servidor guarda os dados. Não faltam dados, e o evento `Waited` mostra o tempo. Se isso demorar demais, o servidor encerra a conexão, e isso é uma falha comum.
- A biblioteca AAC ignora dados incorretos e não informa isso. Por isso, o próprio overseer examina os cabeçalhos dos quadros AAC. O cabeçalho do próximo quadro deve vir diretamente depois de cada quadro.

- Cada segmento HLS tem um número. Depois de um segmento que falta, `Segment::interrupted` é verdadeiro, e as primeiras amostras têm a interrupção `Lost`.
- MPEG-TS e MP4 contêm tempos. Se o tempo e o áudio tiverem uma diferença de mais de 0,1 s de um bloco para o próximo, as amostras têm a interrupção `Lost`. O valor deve ser maior que um quadro, por isso uma perda mais curta fica escondida em MPEG-TS e MP4. O MPEG-TS também conta os seus pacotes.

Se um servidor Icecast remover um quadro AAC inteiro do stream, o overseer não consegue descobrir, porque os quadros não têm números.

Uma estação HLS pode declarar que duas gravações ou dois codificadores se encontram em um segmento, por exemplo para um anúncio. Ali não faltam dados. Mas o decodificador deve começar de novo, por isso as primeiras amostras têm a interrupção `Discontinuity`. Se o formato for diferente, ela é `NewFormat`.

### Início do AAC

Os primeiros quadros AAC depois de uma interrupção não estão corretos. Em 2027-01-02, iniciamos o decodificador em posições diferentes de streams reais e comparamos as amostras com as de um decodificador que começou antes:

| Stream | Inícios | Resultado |
|---|---|---|
| AAC-LC, 2 estações | 80 | Dois quadros estão incorretos. Os próximos estão corretos |
| HE-AAC v2, 1 estação | 40 | Os dados da imagem estéreo vieram depois de 10 quadros ou menos, e as amostras ficaram corretas até 4 quadros depois |

O overseer não mede os primeiros 3 quadros do AAC-LC nem os primeiros 24 quadros do HE-AAC (aproximadamente 1 s). No HE-AAC, permanece uma pequena diferença de aproximadamente -30 a -50 dB, porque o decodificador substitui uma parte do sinal por ruído.

## Velocidade do servidor

Um reprodutor espera algum tempo e depois começa a tocar. `Delivery::necessary_wait` é o tempo que ele deve esperar depois dos primeiros dados, para não parar mais tarde. `ahead` é a diferença entre o áudio e o tempo. Se ela sempre diminuir, o servidor é lento demais. No HLS, o áudio de um segmento inteiro chega em pouco tempo, por isso o tempo sem dados geralmente fica próximo da duração-alvo.

## Segurança

Todos os dados vêm de outro computador, por isso não confie neles. Mantenha um limite para cada tamanho e cada tempo. Mostre um texto somente depois de `clean_text`.

Um endereço com nome de usuário é recusado, e ainda não há função para senhas. Um servidor pode enviar o overseer para qualquer endereço `http` ou `https`, também para um da rede local. O overseer envia somente um pedido sem dados secretos e mostra o endereço.

## Testes

Os testes usam servidores simulados no mesmo computador. Eles testam conexões perdidas, silêncio, playlists, servidores antigos, redirecionamentos, páginas incorretas, certificados, um proxy e um programa lento demais. Para o HLS, eles também testam segmentos que faltam ou são interrompidos, playlists antigas, partes de arquivos, a seleção de uma versão e uma estação que para ou começa de novo. `cargo xtask test-aac` também testa os streams com a biblioteca AAC real.

Para ler uma estação real, use este comando:

```
cargo run --release -p overseer-input --example stream-test -- <endereço> [--time <segundos>] [--aac <biblioteca>] [--proxy <endereço>] [--bit-rate <bit/s>] [--versions] [--version <número>] [--segments]
```

`--versions` mostra as versões de áudio de uma estação HLS, e `--version 2` lê a segunda. O programa mostra a conexão, os títulos, as falhas e o loudness. Não adicione gravações de estações reais ao repositório.

Em 2027-01-02, lemos 8 streams de 6 estações com este programa, por meio de um proxy: MP3 em 24, 44,1 e 48 kHz, AAC-LC, HE-AAC v2 e FLAC. Em 34 s de uma estação MP3, o loudness integrado e o true peak concordam com o FFmpeg em até 0,1 dB. Depois da adição do FLAC e do Opus, lemos 9 streams de 7 estações: 3 com Opus, 5 com FLAC em Ogg e 1 com FLAC sem contêiner.

Para o HLS, lemos 4 estações ao vivo de 3 empresas no mesmo dia: AAC-LC e HE-AAC em MPEG-TS, e HE-AAC v2 sem contêiner, com títulos em tags ID3. Também lemos dois filmes de teste, com MPEG-TS e MP4. Para um sinal calculado em MPEG-TS, MP4 e ADTS com AAC, Opus e FLAC, o loudness integrado concorda com o do original em até 0,1 dB. O próprio codificador MP3 diminuiu o nível em 0,4 dB, e o FFmpeg dá o mesmo valor para esse arquivo.

Estes testes ainda não foram feitos: um servidor Shoutcast antigo real, uma estação HLS ao vivo com MP4, xHE-AAC em um stream, operação por muitas horas e um Raspberry Pi.
