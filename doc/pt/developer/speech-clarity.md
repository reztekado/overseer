<!-- en: 4ae592c6491e504e -->
# Clareza da fala

O `SpeechMeter`, no crate `overseer-audio`, mede a clareza da fala em relação a música, ruído e distorção, e também o loudness da fala. O valor é menor se a voz estiver muito mais baixa que o programa. É uma estimativa com escala própria. Não é uma norma, por isso não há resultado de aprovação ou reprovação.

As redes e a escala são as do medidor de fala do Desvio75. O programa ainda não o mostra, porque a página web e as configurações não existem.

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
6. A diferença média dos últimos 10 s se torna um valor de 0 % a 100 %.
7. O medidor compara o loudness da fala com o LUFS-L e diminui o valor se a fala estiver baixa demais.

O loudness da fala é a potência média com ponderação K dos últimos 10 s, somente das partes com fala.

## O nível da voz

O ouvinte ajusta o volume para o programa. Se depois a voz estiver muito mais baixa, o ouvinte precisa mudar o volume, e isso é um problema da transmissão. Por isso, o LUFS-L é a âncora:

- O volume do sinal completo não tem efeito. Com ruído 4 dB abaixo da voz, a clareza em -20 dB concorda com a de 0 dB em até 1 ponto.
- Uma voz muito mais baixa que o programa recebe um valor menor. As redes sozinhas não fazem isso: elas davam 100 % a uma voz limpa 20 LU abaixo da música.

`above_programme` é o loudness da fala menos o LUFS-L médio nos momentos com fala. Assim, música alta depois da voz não tem efeito. A clareza muda com ele desta forma:

| `above_programme` | Parte da clareza que fica |
|---|---|
| -5 LU ou mais | 100 % |
| -10 LU | 50 % |
| -15 LU ou menos | 0 % |

O início da faixa vem da zona de conforto dos ouvintes na [EBU Tech 3343](https://tech.ebu.ch/docs/tech/tech3343.pdf), que vai até aproximadamente 5 LU abaixo do alvo. O fim da faixa é uma escolha. Não houve teste com ouvintes.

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

- **A âncora se adapta a uma voz baixa.** Uma voz limpa 10 LU abaixo da música anterior teve 30 % depois de 5 s, 49 % depois de 10 s e 96 % depois de 13 s. Depois disso, a voz é o programa. Assim, uma parte longa e baixa recebe um valor baixo somente no início.
- **Fala e música ao mesmo tempo têm um só loudness.** Se a voz estiver baixa sob música contínua, `above_programme` não mostra isso. As redes encontram esse problema.
- **Os primeiros 0,4 s não têm âncora.** O nível do sinal pode ter um pequeno efeito nos primeiros resultados.
- **Não houve comparação com ouvintes.** A escala vem de 64 misturas com níveis conhecidos. O valor médio foi de 82 % com a voz 20 dB acima do fundo, 54 % com 4 dB e 21 % com -5 dB.
- **Cada voz tem o seu próprio valor usual.** As diferenças são de 10 % a 20 %. Compare a mesma voz com ajustes diferentes, e não duas vozes diferentes.
- **Rap e algumas músicas contam como fala.**
- A rede conhece somente os sons da língua. Ela não mostra se o ouvinte conhece as palavras.

## Diferenças em relação ao Desvio75

O Desvio75 não usa o LUFS-L. Nele, o nível do sinal muda a clareza: a mesma mistura tinha 56 % em 0 dB e 12 % em -20 dB. Antes desta mudança, a clareza concordava com a do Desvio75 em até 0,005 ponto em 44,1, 48 e 96 kHz. O loudness da fala concorda em até 0,03 LU, com uma exceção: acima de 48 kHz, o overseer remove do loudness o áudio acima de 24 kHz, como a BS.1770-6 especifica.

O `restart` remove todas as amostras e valores guardados. O Desvio75 os mantinha depois de uma lacuna.

Em um Intel Xeon, o medidor precisa de aproximadamente 50 ms para 1 s de áudio. Não há medição em um Raspberry Pi.
