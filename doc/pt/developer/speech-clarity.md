<!-- en: 8e74d105211da7c4 -->
# Clareza da fala

O `SpeechMeter`, no crate `overseer-audio`, mede a clareza da fala em relação a música, ruído e distorção, e também o loudness da fala. O valor é menor se a voz estiver muito mais baixa que o programa. É uma estimativa com escala própria. Não é uma norma, por isso não há resultado de aprovação ou reprovação.

As redes são as do medidor de fala do Desvio75. A escala é diferente. O programa ainda não o mostra, porque a página web e as configurações não existem.

## Método

O método é o LEAP (Listening Effort prediction from Acoustic Parameters). Estes documentos o descrevem:

- R. Huber, C. Spille e B. T. Meyer, [Single-Ended Prediction of Listening Effort Based on Automatic Speech Recognition](https://www.isca-archive.org/interspeech_2017/huber17_interspeech.pdf), Interspeech 2017
- R. Huber et al., [Improvement of broadcast speech intelligibility based on instantaneous listening effort](http://www.pub.dega-akustik.de/DAGA_2021/data/articles/000113.pdf), DAGA 2021
- R. Huber e J. Rennies, [slides com a fórmula](https://docbox.etsi.org/Workshop/2022/11STQWORKSHOP/SESSION01/FRAUNHOFERIDMT_Rennies-Hochmuth.pdf), ETSI STQ Workshop 2022

O medidor faz estas etapas:

1. Ele cria um sinal mono com 16 kHz.
2. Ele muda o nível do sinal completo para -23 LUFS. A âncora é o LUFS-L, que é o loudness dos últimos 10 s com os dois gates da BS.1770-6. O [medidor de punch](punch.md) usa a mesma âncora.
3. A rede Silero VAD encontra as partes com fala. Cada decisão usa 32 ms.
4. Uma parte de uma rede do Vosk dá a probabilidade de 40 sons da fala a cada 30 ms.
5. O medidor compara as probabilidades com as de 0,36 s a 0,81 s antes. Na fala clara, elas são muito diferentes. Música ou ruído as tornam parecidas.
6. A diferença média dos últimos 10 s se torna um valor em porcentagem, com uma [escala que segue o STI](#a-escala).
7. O medidor compara o loudness da fala com o LUFS-L e com o LUFS-I (o loudness integrado desde o início) e diminui o valor se a fala estiver baixa demais.

O loudness da fala é a potência média com ponderação K dos últimos 10 s, somente das partes com fala.

## A escala

A escala segue o índice de transmissão da fala (STI) da IEC 60268-16, em que 100 % é um STI de 1. O STI precisa de um sinal de teste conhecido ou da voz limpa. O medidor não os tem, por isso o valor é somente uma estimativa do STI.

A escala é uma linha reta: 20 % mais 7,3 % para cada unidade da diferença média. Ela vem de 14 vozes, cada uma misturada com ruído rosa, ruído branco, ruído com o espectro da fala e reverberação. O STI de cada mistura foi calculado com as fórmulas da edição 5. O cálculo concorda com casos de teste da norma em até 0,01. Ele não contém o mascaramento entre bandas nem o limiar de audição, porque eles precisam do nível no ouvinte.

| Sinal | Clareza média (menor - maior) | STI calculado |
|---|---|---|
| Voz 30 dB acima do ruído rosa | 93 % (77 % - 100 %) | 0,99 |
| 12 dB acima | 79 % (59 % - 97 %) | 0,79 |
| 6 dB acima | 65 % (48 % - 84 %) | 0,61 |
| Mesmo nível | 46 % (34 % - 64 %) | 0,42 |
| 6 dB abaixo | 29 % (22 % - 39 %) | 0,24 |
| Somente reverberação de 2 s | 50 % (34 % - 60 %) | 0,44 |

Para uma voz que não está no cálculo da linha, o erro é de 0,08 (RMS) em STI.

## As zonas

A clareza tem três zonas, que a página web pode mostrar como uma cor. Elas dão um resultado rápido, mas não são uma aprovação ou reprovação.

| Zona | Clareza | Cor |
|---|---|---|
| `Clear` | 55 % ou mais | Verde |
| `Problematic` | 40 % a 55 % | Amarelo |
| `Unclear` | Menos de 40 % | Vermelho |

A IEC 60268-16 chama de bom um STI de 0,60 ou mais, e de fraco ou ruim um STI abaixo de 0,45. Os limites do medidor são 5 pontos mais baixos por dois motivos: o valor de algumas vozes claras é baixo demais, e uma comparação com o medidor de outro fabricante dá então a mesma cor para mais sinais.

| Sinal (14 vozes) | STI | Verde | Amarelo | Vermelho |
|---|---|---|---|---|
| 12 dB acima do ruído rosa | 0,79 | 14 | 0 | 0 |
| 6 dB acima | 0,61 | 9 | 5 | 0 |
| Mesmo nível | 0,43 | 1 | 8 | 3 |
| 3 dB abaixo | 0,34 | 0 | 2 | 10 |
| Somente reverberação de 2 s | 0,44 | 2 | 10 | 1 |

Onde a soma é menor que 14, o medidor encontrou pouca fala.

A zona muda somente quando a clareza está 3 pontos depois de um limite. Por exemplo, o verde se torna amarelo abaixo de 52 %, e o amarelo se torna verde em 58 %. Em 20 minutos de fala com ruído perto de um limite, isso diminuiu o número de mudanças de 94 para 38. Depois de um tempo sem fala, a zona começa de novo sem essa distância.

## O nível da voz

O ouvinte ajusta o volume para o programa. Se depois a voz estiver muito mais baixa, o ouvinte precisa mudar o volume, e isso é um problema da transmissão. Por isso, o loudness do programa é a âncora:

- O nível do sinal completo não tem efeito. Com ruído 4 dB abaixo da voz, a clareza em -20 dB concorda com a de 0 dB em até 1 ponto.
- Uma voz muito mais baixa que o programa recebe um valor menor. As redes sozinhas não fazem isso: com a escala do Desvio75, uma voz limpa 20 LU abaixo da música tinha 100 %.

O nível da medição é o do canal. O máximo é 0 dB true peak para um stream e um desvio de ±75 kHz para FM. O volume de escuta do overseer não o muda. Assim, uma diminuição do nível durante uma medição é uma mudança da transmissão, e não do medidor.

Os dois valores do programa têm funções diferentes:

- O **LUFS-L** (10 s) se adapta rapidamente. Ele controla o nível para as redes e encontra na hora uma voz baixa depois de uma parte alta.
- O **LUFS-I** se adapta lentamente. Ele mantém o valor baixo enquanto a voz continua baixa, quando o LUFS-L já é o loudness da voz.

O medidor usa o maior dos dois em cada momento com fala. `above_programme` é o loudness da fala menos a média desses valores. Assim, música alta depois da voz não tem efeito. A clareza muda com ele desta forma:

| `above_programme` | Parte da clareza que fica |
|---|---|
| -5 LU ou mais | 100 % |
| -10 LU | 50 % |
| -15 LU ou menos | 0 % |

Estes documentos da EBU (todos de novembro de 2023) apoiam o início da faixa:

- [R 128 s4](https://tech.ebu.ch/publications/r128s4), para conteúdo de cinema: o loudness do programa menos o loudness do diálogo não deve ser maior que 5 LU.
- [Tech 3343](https://tech.ebu.ch/publications/tech3343): a zona de conforto dos ouvintes vai até aproximadamente 5 LU abaixo do alvo.
- [Tech 3401](https://tech.ebu.ch/publications/tech3401), para rádio: uma voz de 1 LU a 3 LU abaixo da música é usual. Por isso, ela não deve ter um efeito grande.

O fim da faixa é uma escolha. Não houve teste com ouvintes.

## Uso

1. Leia o arquivo `speech/speech.safetensors` e passe o conteúdo para `SpeechNetworks::read`. O arquivo não faz parte do arquivo do programa. Consulte [a página dele](../../../speech/README.md) (em inglês) para ver as licenças.
2. Crie um `SpeechMeter` com as redes e a taxa de amostragem. Todas as taxas usuais de 16 kHz a 384 kHz são possíveis.
3. Chame `process` com as amostras dos canais esquerdo e direito. O tamanho dos blocos não muda os resultados.
4. Chame `speech` para obter os resultados. Eles começam depois de 2 s de fala e param 2 s depois do fim dela. Sem fala, o resultado é `None`.
5. Se a origem perder amostras, chame `restart` antes do próximo bloco.

O `process` reserva memória e precisa de muito tempo do processador. Não o chame na callback de uma placa de som.

Para medir um arquivo WAV:

```
cargo run --release -p overseer-audio --example measure-wav -- arquivo.wav speech/speech.safetensors
```

## Limites conhecidos

- **Em uma entrada analógica de placa de som, uma pessoa pode mudar o ganho.** Se o ganho diminuir durante uma medição, o LUFS-I mantém o valor baixo por muito tempo. Chame `restart` depois dessa mudança. Esse limite não ocorre com streams e FM, porque o nível deles tem um máximo fixo (consulte [O nível da voz](#o-nível-da-voz)).
- **O LUFS-I também se adapta.** Depois de 60 s de música, uma voz limpa 10 LU mais baixa teve 20 % depois de 10 s, 32 % depois de 60 s, 59 % depois de 120 s e 77 % depois de 300 s. Sem a música, ela teve 97 %. O tempo aumenta com a duração do programa antes da voz.
- **Fala e música ao mesmo tempo têm um só loudness.** Se a voz estiver baixa sob música contínua, `above_programme` não mostra isso. As redes encontram esse problema.
- **Os primeiros 0,4 s não têm âncora.** O nível do sinal pode ter um pequeno efeito nos primeiros resultados.
- **Não houve comparação com ouvintes.** A [escala](#a-escala) vem de valores calculados.
- **O valor não fica abaixo de 20 % se o único problema for ruído ou reverberação.** Com mais ruído, o medidor não encontra fala, e não há resultado. Somente o nível da voz pode diminuir mais o valor.
- **Cada voz tem o seu próprio valor usual.** Quase sem ruído (30 dB abaixo da voz), as vozes tiveram de 77 % a 100 %. Compare a mesma voz com ajustes diferentes, e não duas vozes diferentes.
- **O valor da fala clara em português é baixo demais.** Há uma única escala para todos os idiomas. A rede foi treinada para o inglês, mas uma rede para o português (vosk-model-small-pt-0.3) deu quase o mesmo valor. Em uma gravação longa de uma conversa em português, as partes quase sem ruído tiveram de 65 % a 79 %, com média de 72 %. Oito outras conversas com processamento de áudio tiveram média de 82 %. Com ruído forte (3 dB abaixo da voz ou mais), a gravação não teve essa desvantagem.
- **O processamento de áudio diminui o valor.** Uma compressão muito forte diminuiu o valor das vozes claras em aproximadamente 13 pontos, e uma compressão moderada em 3 a 4 pontos.
- **Rap e algumas músicas contam como fala.**
- A rede conhece somente os sons da língua. Ela não mostra se o ouvinte conhece as palavras.

## Diferenças em relação ao Desvio75

O Desvio75 não usa o loudness do programa. Nele, o nível do sinal muda a clareza: uma mistura com ruído tinha 56 % em 0 dB e 12 % em -20 dB. A escala também é diferente: no Desvio75, a maioria das vozes claras tem exatamente 100 %, e uma voz 6 dB abaixo do ruído tem aproximadamente 0 %. Antes destas mudanças, a clareza concordava com a do Desvio75 em até 0,005 ponto em 44,1, 48 e 96 kHz. O loudness da fala concorda em até 0,03 LU, com uma exceção: acima de 48 kHz, o overseer remove do loudness o áudio acima de 24 kHz, como a BS.1770-6 especifica.

O `restart` remove todas as amostras e valores guardados, e o LUFS-I começa de novo. O Desvio75 os mantinha depois de uma lacuna.

Em um Intel Xeon, o medidor precisa de aproximadamente 50 ms para 1 s de áudio. Não há medição em um Raspberry Pi.
