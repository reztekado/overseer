<!-- en: 1845484e359b4ad3 -->
# Clareza da fala

O `SpeechMeter`, no crate `overseer-audio`, mede a clareza da fala em relação a música, ruído e distorção, e também o loudness da fala. É uma estimativa com escala própria. Não é uma norma, por isso não há resultado de aprovação ou reprovação.

O medidor é uma versão do medidor de fala do Desvio75, com as mesmas redes e a mesma escala. O programa ainda não o mostra, porque a página web e as configurações não existem.

## Método

O método é o LEAP (Listening Effort prediction from Acoustic Parameters). Estes documentos o descrevem:

- R. Huber, C. Spille e B. T. Meyer, [Single-Ended Prediction of Listening Effort Based on Automatic Speech Recognition](https://www.isca-archive.org/interspeech_2017/huber17_interspeech.pdf), Interspeech 2017
- R. Huber et al., [Improvement of broadcast speech intelligibility based on instantaneous listening effort](http://www.pub.dega-akustik.de/DAGA_2021/data/articles/000113.pdf), DAGA 2021
- R. Huber e J. Rennies, [slides com a fórmula](https://docbox.etsi.org/Workshop/2022/11STQWORKSHOP/SESSION01/FRAUNHOFERIDMT_Rennies-Hochmuth.pdf), ETSI STQ Workshop 2022

O medidor faz estas etapas:

1. Ele cria um sinal mono com 16 kHz.
2. A rede Silero VAD encontra as partes com fala. Cada decisão usa 32 ms.
3. Uma parte de uma rede do Vosk dá a probabilidade de 40 sons da fala a cada 30 ms.
4. O medidor compara as probabilidades com as de 0,36 s a 0,81 s antes. Na fala clara, elas são muito diferentes. Música ou ruído as tornam parecidas.
5. A diferença média dos últimos 10 s se torna um valor de 0 % a 100 %.

O loudness da fala é a potência média com ponderação K dos últimos 10 s, somente das partes com fala.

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

- **O nível do sinal muda a clareza.** Com ruído 4 dB abaixo da voz, a voz de teste tem uma clareza de 56 %. A mesma mistura com um nível 20 dB menor tem 12 %. Por isso, um sinal baixo pode mostrar um valor muito menor que o correto.
- **Não houve comparação com ouvintes.** A escala vem de 64 misturas com níveis conhecidos. O valor médio foi de 82 % com a voz 20 dB acima do fundo, 54 % com 4 dB e 21 % com -5 dB.
- **Cada voz tem o seu próprio valor usual.** As diferenças são de 10 % a 20 %. Compare a mesma voz com ajustes diferentes, e não duas vozes diferentes.
- **Rap e algumas músicas contam como fala.**
- A rede conhece somente os sons da língua. Ela não mostra se o ouvinte conhece as palavras.

## Diferenças em relação ao Desvio75

Para um sinal de teste de 40 s com fala, música e ruído, a clareza concorda com a do Desvio75 em até 0,005 ponto em 44,1, 48 e 96 kHz. O loudness da fala concorda em até 0,03 LU, com uma exceção: acima de 48 kHz, o overseer remove do loudness o áudio acima de 24 kHz, como a BS.1770-6 especifica.

O `restart` remove todas as amostras e valores guardados. O Desvio75 os mantinha depois de uma lacuna.

Em um Intel Xeon, o medidor precisa de aproximadamente 50 ms para 1 s de áudio. Não há medição em um Raspberry Pi.
