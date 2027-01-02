<!-- en: 0471a75eace08c25 -->
# Decodificadores FLAC e Opus

O overseer decodifica FLAC e Opus com as bibliotecas C originais da Xiph.Org Foundation, libFLAC e libopus. As duas bibliotecas são uma parte do arquivo do programa. [native/flac.md](../../../native/flac.md) e [native/opus.md](../../../native/opus.md) contêm as versões, as licenças e as opções delas.

## Partes

| Parte | Conteúdo |
|---|---|
| `crates/flac-sys` | O código-fonte da libFLAC e a interface que decodifica um quadro |
| `crates/opus-sys` | O código-fonte da libopus e a interface que decodifica um pacote |
| `crates/overseer-input/src/stream/ogg.rs` | Lê as páginas de um stream Ogg |
| `crates/overseer-input/src/stream/flac.rs` | FLAC com e sem Ogg |
| `crates/overseer-input/src/stream/opus.rs` | Opus em Ogg |

Use estas partes com `stream::Decoder`. [Streams da internet](streams.md) o descreve.

O próprio overseer lê o Ogg, e não usa a biblioteca libogg. Assim, ele conhece o número de cada página e consegue encontrar cada perda.

## Amostras

| | FLAC | Opus |
|---|---|---|
| Taxa de amostragem | A do stream | Sempre 48 kHz |
| Exatidão | Exata para 24 bits ou menos. Amostras de 32 bits são arredondadas para números de ponto flutuante de 32 bits | O decodificador calcula com números de ponto flutuante de 32 bits |
| Acima do fundo de escala | Não é possível | É possível. O decodificador não limita o sinal |
| `bits` | O número de bits do quadro | Não disponível |
| Canais | 1 a 8 | 1 a 8. Ambisonics não é aceito |

O cabeçalho de um stream Opus pode conter um ganho. Todo reprodutor deve usá-lo (RFC 7845), por isso o overseer também o usa. Os valores de ReplayGain e R128 nas tags são somente recomendações para o reprodutor. O overseer os mostra no texto do título, mas não altera o nível.

Em um stream Opus, as primeiras amostras não são uma parte do áudio. O cabeçalho informa o número delas, e a última página informa o fim exato. O decodificador remove as outras amostras.

As posições dos canais são as comuns de cada formato. O overseer não lê a tag `WAVEFORMATEXTENSIBLE_CHANNEL_MASK`, com a qual um stream FLAC pode declarar outras posições.

## Títulos

A maioria das estações inicia um novo stream Ogg para cada música, e as tags dele contêm o título. O decodificador as entrega como `Output::Title`. `title` contém o artista e o título, e `text` contém todas as tags que não são maiores que 4 kB.

Um novo stream não é uma interrupção, se o último teve um fim correto. A medição continua. Se a última página faltar, as próximas amostras têm a interrupção `Lost`.

## Interrupções

| Valor | Motivo |
|---|---|
| `Start` | As primeiras amostras de uma conexão |
| `Lost` | O número de uma página Ogg ou de um quadro FLAC, ou a posição de uma página Opus, mostra que faltam dados |
| `Damaged` | A soma de verificação de um quadro FLAC não está correta, ou a biblioteca recusa os dados |

Uma página Ogg danificada é ignorada, e então é uma página que falta.

Um quadro FLAC não precisa dos quadros anteriores. Por isso, somente um quadro tem a interrupção. As amostras dele estão corretas, mas falta o áudio anterior a elas.

O FLAC sem Ogg não contém o tamanho de um quadro. O decodificador encontra o fim com a soma de verificação e com o cabeçalho do próximo quadro. Por isso, ele entrega cada quadro quando o próximo começa.

### Início do Opus

Se um decodificador Opus começa no meio de um stream, as primeiras amostras dele não estão corretas. A RFC 7845 recomenda ignorar 80 ms. Isso é suficiente para ouvir, mas não para medir. Em 2027-01-02, iniciamos o decodificador em posições diferentes e comparamos as amostras com as de um decodificador que começou antes. A tabela mostra a maior diferença de todos os inícios, relativa ao fundo de escala:

| Stream | Inícios | Depois de 80 ms | Depois de 200 ms | Depois de 400 ms |
|---|---|---|---|---|
| Estação, música e fala, aproximadamente 100 kbit/s | 61 | 3,2e-3 | 7,8e-5 | 1,5e-7 |
| Estação, música, 64 kbit/s | 19 | 1,1e-1 | 1,1e-3 | 1,3e-6 |
| Testes oficiais 01 e 08 | 50 | 2,0e-2 | 2,1e-4 | 4,9e-7 |
| Testes oficiais 02 e 12 (modo de fala) | 50 | 7,8e-2 | 1,7e-2 | 9,8e-4 |

Por isso, o overseer não mede os primeiros 0,5 s depois de um início no meio de um stream ou depois de uma perda. No modo de fala, uma pequena diferença permanece um pouco mais. Se a conexão recebe o início de um stream Opus, somente o primeiro pacote dele tem a interrupção.

## Exatidão

Fizemos estes testes em 2027-01-02:

| Teste | Resultado |
|---|---|
| Os 12 streams de teste oficiais do Opus (RFC 8251), em estéreo e em mono, com o programa oficial `opus_compare` | Todos os 24 passam. A qualidade é de 99,8 % ou mais em estéreo e de 96,2 % ou mais em mono |
| Os 64 arquivos comuns (`subset`) dos [arquivos de teste FLAC](https://github.com/ietf-wg-cellar/flac-test-files) da IETF | As amostras de todos os arquivos são exatas. Nós as comparamos com a soma MD5 em cada arquivo |
| Os 11 arquivos incomuns e os 11 arquivos com falhas da mesma coleção | O overseer decodifica todos, e nenhum arquivo para o programa. 12 deles têm uma soma que concorda com as nossas amostras. Os outros não têm soma, ou a causa da diferença é conhecida: 32 bits, ou um quadro que não é permitido ou tem o início danificado |

Os arquivos de teste não estão no nosso repositório.

As amostras do FLAC são as mesmas em cada processador. Os últimos bits das amostras do Opus podem ser diferentes em cada sistema, porque o sistema calcula algumas funções.

## Velocidade

Em um servidor x86, os decodificadores são aproximadamente 340 a 1200 vezes mais rápidos que o tempo real para o Opus, e aproximadamente 900 vezes para o FLAC com 48 kHz e dois canais. O overseer usa somente a versão C das bibliotecas, e não os arquivos delas para instruções especiais do processador. Um teste em um Raspberry Pi ainda não foi feito.

## Testes

Os testes usam streams curtos com um tom calculado. Eles removem e danificam páginas e quadros, e começam no meio de uma música. Para decodificar um arquivo e ver os dados, os níveis e as interrupções dele, use este comando:

```
cargo run --release -p overseer-input --example stream-file -- <arquivo> [saída]
```

Depois de uma mudança da versão de uma biblioteca, faça os testes de exatidão outra vez com a `saída`, que contém as amostras. Os streams de teste do Opus não têm um contêiner Ogg, por isso você deve primeiro colocar cada pacote em uma página Ogg.
