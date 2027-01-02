<!-- en: 6059b7b0809d76a3 -->
# Decodificador MP3

O overseer decodifica MPEG-1, MPEG-2 e MPEG-2.5 layer III com a biblioteca C mpg123, que é uma parte do arquivo do programa. [native/mpg123.md](../../../native/mpg123.md) contém a versão, a licença e as opções dela.

## Partes

| Parte | Conteúdo |
|---|---|
| `crates/mpg123-sys` | O código-fonte do mpg123 e a interface que decodifica um quadro |
| `crates/overseer-input/src/mp3.rs` | Encontra os quadros e encontra as amostras que não estão corretas. Use esta parte |

O mpg123 calcula com números de ponto flutuante de 32 bits. O decodificador não altera o nível, e não limita nem reamostra o sinal. Por isso, uma amostra pode ficar acima do fundo de escala. Os valores de ReplayGain estão disponíveis em `Info`, mas o decodificador não os aplica.

## Uso no código

1. Abra um `Decoder` para cada stream.
2. Entregue os dados a `decode` até que o resultado seja `NeedData`. Os blocos podem ter qualquer tamanho. Remova antes os títulos das músicas do servidor de rádio (metadados ICY).
3. Não meça um quadro com uma `interruption`. As amostras dele são silêncio ou começam a partir do silêncio.
4. Depois de uma nova conexão, chame `data_lost`.
5. No fim de um arquivo, chame `finish` até que o resultado seja `NeedData`.

`info` dá os dados do codificador, se o stream tiver um quadro de informação: o nome do codificador, o atraso dele e o ReplayGain. O decodificador não remove amostras no início nem no fim. O atraso do decodificador é a constante `DELAY`, 529 amostras.

## Interrupções

Um quadro MP3 pode usar até 511 bytes dos quadros anteriores. As suas primeiras 1056 amostras também contêm uma parte do áudio anterior. Por isso, uma interrupção altera mais de um quadro, frequentemente de dois a quatro. `interruption` tem um valor até que as amostras estejam corretas outra vez:

| Valor | Motivo |
|---|---|
| `Start` | O stream começou, e os dados anteriores ao início não são conhecidos |
| `Lost` | Faltam alguns bytes, ou `data_lost` foi chamada |
| `Damaged` | Os dados não são válidos, a soma de verificação não está correta, ou uma amostra está mais de 24 dB acima do fundo de escala |
| `NewFormat` | A taxa de amostragem ou o número de canais mudou |

O decodificador entrega um quadro quando tem o cabeçalho do próximo quadro. Para encontrar o primeiro quadro, ele examina três quadros, porque os dados de áudio podem parecer um cabeçalho.

O decodificador não consegue encontrar todos os danos:

- Se faltarem quadros inteiros, o decodificador só descobre isso quando o próximo quadro precisa dos dados que faltam. Em um teste com um stream de 128 kbit/s, ele encontrou 44 de 60 perdas de um quadro. Depois disso, até três quadros tinham amostras incorretas. `data_lost` evita este problema.
- A maioria dos erros de bit nos dados de áudio não pode ser encontrada, porque a soma de verificação não inclui estes dados. As conexões TCP não têm estes erros.

Alguns codificadores gravam somas de verificação incorretas. Uma soma de verificação só é um motivo para `Damaged` se o stream já teve uma soma correta antes.

## Exatidão

Comparamos o decodificador em 2027-01-02 com o método da ISO/IEC 11172-4. Os limites para a exatidão completa são um erro RMS de 8.8e-6 e um erro máximo de 6.1e-5, relativos à escala completa de -1 a +1.

| Stream | Referência | Erro RMS | Erro máximo |
|---|---|---|---|
| `compl.bit`, o teste oficial da ISO/IEC 11172-4 | Oficial, 24 bits | 2.2e-8 | 1.7e-7 |
| 9 outros streams da ISO: `he_32khz`, `he_44khz`, `he_48khz`, `he_free`, `hecommon`, `si`, `si_block`, `si_huff`, `sin1k0db` | minimp3, 16 bits | 4.9e-6 ou menos | 1.6e-5 ou menos |
| 5 streams MPEG-2 | minimp3, 16 bits | 4.4e-6 ou menos | 7.8e-6 ou menos |
| Estéreo de intensidade em 8, 24 e 48 kHz, e mono como estéreo de intensidade | MAD ou l3dec, 24 bits | 7.7e-8 ou menos | 8.8e-7 ou menos |

As referências de 16 bits têm um erro de arredondamento de 4.4e-6, por isso não podem mostrar um valor menor. Somente a primeira linha é o teste oficial. Não temos as referências oficiais para MPEG-2 (ISO/IEC 13818-4).

Estes resultados têm limites conhecidos:

- No stream `he_mode` da ISO, que muda entre mono e estéreo, 2 de 114 partes são diferentes da referência. O decodificador as marca com `NewFormat`.
- Nos streams `test45` e `test46` do minimp3, que têm estéreo de intensidade, 14 partes de cada um são diferentes. O mpg123, o FFmpeg, o Symphonia e o minimp3 não concordam ali, e não temos uma referência oficial.

Os streams de teste vêm do [projeto mpg123](https://scm.orgis.org/mpg123/test/compliance/) e do [projeto minimp3](https://github.com/lieff/minimp3). Eles não estão no nosso repositório, porque não sabemos se podemos distribuí-los.

### Escolha do decodificador

O dono do projeto queria a biblioteca Symphonia, em Rust, somente se ela fosse tão exata quanto o mpg123. O Symphonia 0.6.1 passa no teste oficial com um erro RMS de 2.9e-8. Mas ele dá amostras incorretas para os blocos mistos de `si_block` (RMS 0.18), não consegue abrir o formato livre e recusa os quadros depois de uma mudança entre mono e estéreo. Por isso, o overseer usa o mpg123.

## Velocidade

Os arquivos em assembler do mpg123 não estão no overseer. Em um servidor x86, a versão em C decodificou um stream de 128 kbit/s aproximadamente 700 vezes mais rápido que o tempo real. A versão AVX é aproximadamente 1,6 vez mais rápida que a versão em C, mas as amostras dela não são iguais em cada bit. Um teste em um Raspberry Pi ainda não foi feito.

## Testes

Os testes usam três streams curtos com um sinal calculado. Eles comparam as amostras com uma soma de verificação constante, por isso cada processador deve dar os mesmos bits. Para decodificar um arquivo e ver os dados, os níveis e as interrupções dele, use este comando:

```
cargo run --release -p overseer-input --example mp3-test -- <arquivo> [saída]
```

Depois de uma mudança da versão do mpg123, faça outra vez o teste de exatidão com `saída`, que contém as amostras. Se somente os últimos bits mudaram, corrija a soma de verificação em `crates/overseer-input/tests/mp3.rs`.
