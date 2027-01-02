<!-- en: e4d3ff89c78ab957 -->
# Decodificador estéreo

O decodificador estéreo transforma o sinal MPX do [sintonizador FM](fm-tuner.md) no áudio dos canais esquerdo e direito. O código está em `overseer_fm::stereo`. O formato do sinal é o da Recomendação ITU-R BS.450-4, 2.2.

## Etapas

| Etapa | Resultado |
|---|---|
| 1. Encontrar a fase do piloto a cada 10 ms, a partir de 0,21 s do sinal | Fase da subportadora de 38 kHz |
| 2. Multiplicar o sinal MPX por uma onda com duas vezes a fase do piloto | Sinal de diferença S = (esquerdo - direito) / 2 |
| 3. Filtrar o sinal MPX e o resultado da etapa 2, e dividir a taxa de amostragem por 10 | M = (esquerdo + direito) / 2 e S, até 15 kHz, 48 kS/s, com a de-ênfase |
| 4. Calcular M + S e M - S | Esquerdo e direito |
| 5. Remover o valor constante | Áudio sem o erro de frequência da portadora |

- Não há malha de controle. Assim, o decodificador não precisa de tempo para sincronizar, e o áudio não afeta a fase.
- O mesmo filtro é usado para M e S, portanto ele não diminui a separação estéreo.
- **Sem piloto, os dois canais têm o mesmo áudio mono.** O piloto precisa ter um desvio de 750 Hz ou mais, e a sua fase precisa ser estável. Se o piloto começa ou para, o nível de S muda em 10 ms ou mais, portanto não há estalo.
- O decodificador não mistura os canais se a recepção é fraca. Muitos rádios fazem isso para diminuir o ruído. O overseer mostra o sinal da estação como ele é.

## Uso

1. Crie um `Decoder` com a taxa de amostragem do sintonizador e a de-ênfase.
2. Chame `process` com a saída do sintonizador. A função escreve o áudio no fim de `left` e `right`. O tamanho dos blocos não muda os resultados.
3. Depois de uma lacuna, chame `restart` antes de processar o próximo bloco.

O nível 1 (0 dB) é um desvio de 75 kHz, antes da de-ênfase. Um valor pode ser maior que 1 se a estação tem desvio demais. O decodificador não o limita.

A amostra de saída `n` depois do início tem o tempo da amostra `10 n + 1253` do MPX. O áudio sai aproximadamente 0,12 s depois do sinal.

A taxa de amostragem do áudio é um décimo da taxa do sintonizador. Se você corrigiu o erro do cristal, ela não é exatamente 48 000 Hz. Para reproduzir o áudio, uma placa de som precisa de mais uma mudança da taxa de amostragem.

## De-ênfase

Uma estação aumenta as frequências altas antes da transmissão. A de-ênfase precisa ter a mesma constante de tempo:

| `Deemphasis` | Uso |
|---|---|
| `Us50` (padrão) | Brasil: 50 µs é o valor preferencial (Anatel, Ato nº 8104/2022, Anexo I, 1.1.3). Também a Europa (BS.450-4) |
| `Us75` | Estados Unidos da América (BS.450-4) |
| `None` | O sinal da estação sem mudança |

Se a estação usa um valor diferente, o nível das frequências altas fica errado. O overseer não consegue descobrir o valor a partir do sinal.

A versão digital comum deste filtro não é exata perto de 15 kHz. Aqui, a de-ênfase faz parte do filtro passa-baixas da etapa 3 e concorda com o filtro analógico.

## Ouvir uma estação

O exemplo `fm-tuner` mostra os níveis do áudio. Para também gravá-lo em um arquivo WAV, use `--audio` com o nome de um arquivo novo:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 20.7 30 --audio station.wav
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 recording.bin 105.1 --audio station.wav --de-emphasis 75
```

O arquivo tem dois canais, 48 kHz e números de ponto flutuante de 32 bits. O programa não muda um arquivo que já existe. Depois de uma lacuna na recepção, o áudio continua sem silêncio.

## Exatidão

Os testes usam estações calculadas com valores conhecidos:

| Teste | Resultado | Limite no teste |
|---|---|---|
| Nível de 0 a 15 kHz, comparado com a de-ênfase ideal | erro menor que 0,003 dB | 0,003 dB |
| Piloto, RDS e todos os sinais a partir de 16,65 kHz | -80 dB ou menos | -79 dB |
| Somente um canal, 30 Hz a 15 kHz: sinal no outro canal | -97 dB ou menos | -70 dB |
| O mesmo: erro no canal com o tom | -71 dB ou menos | -70 dB |
| Erro de 4 Hz no piloto e de 2 kHz na portadora | erro de -83 dB ou menos | -70 dB |
| Caminho completo com 8 bits e ruído, nível de -3 dB e -15 dB | ruído a menos de 1 % do de um receptor ideal | 5 % |

0 dB é um desvio de 75 kHz. A etapa que remove o valor constante diminui 20 Hz em 0,01 dB.

Todos os processadores dão o mesmo resultado para as mesmas amostras.

Três gravações de uma estação real, de 3 s cada, foram decodificadas em estéreo. Para uma delas, o áudio foi comparado com o do programa anterior Desvio75: os níveis concordam com uma diferença máxima de 0,002 dB de 30 Hz a 15 kHz.

## Limites conhecidos

- A separação estéreo de uma estação real também depende dos filtros do receptor e da [recepção por vários caminhos](multipath.md). O seu valor ainda não é medido, porque isso exige um sinal de teste em somente um canal.
- O decodificador usa a fase do piloto que a estação transmite. Ele não mede nem corrige um erro de fase entre o piloto e a subportadora. Esse erro diminui S.
- Não houve teste de velocidade em um Raspberry Pi.
