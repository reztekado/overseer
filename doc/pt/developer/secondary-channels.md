<!-- en: 5df1d792e6086725 -->
# Canais secundários acima do RDS

O `overseer_fm::secondary::Receiver` examina o sinal MPX de 60 a 99 kHz. Ele encontra as três subportadoras superiores do RDS2 (66,5, 71,25 e 76 kHz), e também outros sinais, por exemplo áudio em uma subportadora. Ele mede o nível de cada sinal. Ele não decodifica os dados do RDS2.

As fontes são a norma IEC 62106, partes 1 (2018) e 2 (2021), e a Recomendação UIT-R BS.643-4.

## Duas perguntas

**Existe um sinal?** O espectro é a média dos últimos 2 s. O ruído aumenta com a frequência, e é diferente para cada estação. Por isso, a curva de ruído vem do mesmo espectro: uma curva suave pelas partes sem sinal. Existe um sinal se estas duas condições são verdadeiras:

- Ele tem pelo menos três vezes a potência do ruído em uma célula de 469 Hz.
- O seu desvio de pico é de 150 Hz ou mais.

**O sinal é RDS2?** Um receptor de símbolos examina cada subportadora com sinal. As etapas são as mesmas do [RDS](rds.md). A resposta é "RDS2" somente se o receptor encontra os blocos da norma com as suas palavras de verificação. Isso precisa de aproximadamente mais 3 s.

| `Kind` | Significado |
|---|---|
| `Rds2` | Fluxo 1, 2 ou 3 do RDS2 |
| `RdsCopy` | Os dados da subportadora de 57 kHz em outra frequência. Isso é distorção ou reflexão, e não RDS2 |
| `Unknown` | Outro sinal. Também pode ser RDS2 nos primeiros segundos, ou RDS2 fraco demais |

Reflexões e distorção também podem causar um sinal do tipo `Unknown`, por exemplo em 76 kHz, que é quatro vezes o piloto. Examine a recepção antes de concluir que a estação transmite esse sinal.

## Nível

O `deviation_hz` tem dois valores. O desvio de pico real está entre eles.

- Para o RDS2, o nível vem dos símbolos, sem o ruído. A definição e a incerteza são as do [RDS](rds.md#medições).
- Para outros sinais, só o valor rms é conhecido. O pico está entre 1,4 e 3 vezes esse valor. A razão é 1,4 para FM, 2,1 para RDS e 2,3 para AM com modulação de 100 %.

Se a distância entre dois outros sinais é menor que 1,9 kHz, eles dão um só resultado.

## Uso

1. Crie um `Receiver` com `Tuner::sample_rate()`. Crie também um receptor de RDS.
2. Chame `process` com a saída do sintonizador para os dois receptores.
3. Depois de uma interrupção, chame `restart` para os dois.
4. Chame `signals` com o receptor de RDS. O resultado é `None` antes dos primeiros 2 s, e uma lista vazia se não há sinal.

O exemplo `fm-tuner` mostra os sinais. Ele também compara a soma do RDS e desses sinais com os [limites da Anatel](fm-limits.md).

## Exatidão

Os testes usam estações calculadas:

| Teste | Resultado | Limite no teste |
|---|---|---|
| Nível do RDS2, 1 a 7,5 kHz, um ou três fluxos, pouco ruído | erro menor que 0,1 % | 1 % |
| O mesmo com relação sinal-ruído de 10 dB | erro menor que 1 % | 3 % |
| Caminho completo com 8 bits, sinal estéreo forte | erro menor que 0,7 % | 2 % |
| FM, AM, um tom, e dados de outros tipos | `Unknown`, e o pico está na faixa | O mesmo |
| Os símbolos do RDS com dados sem blocos | `Unknown` | O mesmo |
| Somente ruído, e uma estação com nível de -35 dB | Nenhum sinal | Nenhum sinal |

Três gravações de 3 s de uma estação real sem RDS2 não deram nenhum sinal. A maior célula de ruído tinha 1,4 vez o valor da curva.

## Limites conhecidos

- Não havia uma estação RDS2 real para um teste.
- O receptor não examina as frequências abaixo de 60 kHz. Em mono, a Anatel permite canais secundários a partir de 20 kHz.
- Um sinal que ocupa quase toda a faixa de 60 a 99 kHz pode parecer ruído.
- Não houve comparação com um instrumento calibrado, nem teste de velocidade em um Raspberry Pi.
