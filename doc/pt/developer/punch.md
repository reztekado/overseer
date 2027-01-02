<!-- en: 246aa12beeab6043 -->
# Punch

O `PunchMeter`, no crate `overseer-audio`, mede com que força o ouvinte sente as batidas da música. É uma estimativa experimental. Não é uma norma, por isso não há resultado de aprovação ou reprovação.

O medidor é uma versão do medidor de punch do Desvio75, com o mesmo método e a mesma escala. O programa ainda não o mostra, porque a página web não existe.

## Método

Estes documentos descrevem o método:

- S. Fenton e H. Lee, [A Perceptual Model of "Punch" Based on Weighted Transient Loudness](https://doi.org/10.17743/jaes.2019.0017), Journal of the AES, 2019
- [Real-Time System for the Measurement of Perceived Punch](https://pure.hud.ac.uk/en/publications/real-time-system-for-the-measurement-of-perceived-punch/), AES 145, 2018

Os artigos não contêm todos os valores. Os outros valores vêm de medições do [Perceptual Punch Tool 1.1](https://zenodo.org/records/4560084), o programa dos autores. O overseer não contém código nem arquivos desse programa.

O medidor faz estas etapas:

1. Ele cria um sinal mono com 44,1 kHz.
2. O `overseer_dsp::transient` mantém somente as mudanças rápidas do áudio e remove os tons constantes.
3. Cinco filtros dividem o resultado em bandas de oitava de 63 Hz a 1 kHz.
4. Em cada banda, o medidor encontra o início de um som: a energia de 0,1 s deve ser maior que a média das três últimas energias mais a mediana das cinco últimas.
5. O medidor soma as potências das bandas em que um som começa. As bandas graves e os inícios rápidos têm um peso maior. Isso dá 20 notas por segundo. Uma nota sem o início de um som é -100 dB.
6. Ele converte as notas para um loudness de -23 LUFS, como nos testes de audição dos autores. Para isso, usa o loudness dos últimos 10 s, com os dois gates da BS.1770-6.

## Resultados

| Valor | Significado |
|---|---|
| `p95` | Os 5 % mais altos das notas dos últimos 7 s estão acima deste valor em dB. Um valor maior é mais punch |
| `p95m` | `p95` em porcentagem de `mean`. Um valor menor é mais punch. O programa dos autores mostra este valor com um sinal de menos |
| `mean` | A média das notas em dB. Ela mostra principalmente quantas notas contêm o início de um som |

Música sem batidas não tem punch. Por isso, um `p95` de -100 dB é o resultado correto para ela. Esse valor ocorre se menos de aproximadamente 5 % das notas contêm o início de um som.

## Uso

1. Crie um `PunchMeter` com a taxa de amostragem. Todas as taxas usuais de 8 kHz a 384 kHz são possíveis.
2. Chame `process` com as amostras dos canais esquerdo e direito. O tamanho dos blocos não muda os resultados.
3. Chame `punch` para obter os resultados. Eles começam depois de 10 s. Sem um loudness acima de -70 LUFS, o resultado é `None`.
4. Se a origem perder amostras, chame `restart` antes do próximo bloco.

O `process` reserva memória. Não o chame na callback de uma placa de som.

O exemplo `measure-wav` também mostra o punch de um arquivo WAV. Consulte [Medições de áudio](audio-measurements.md).

## Limites conhecidos

- **Batidas muito lentas podem parecer ausência de batidas.** Com uma batida de teste a cada 2 s, o `p95` variou entre -18 dB e -100 dB. Com 40 batidas por minuto ou mais, isso não ocorreu.
- **A banda mais grave é forte demais.** O programa dos autores usa valores de filtro com somente quatro casas decimais. Isso aumenta o nível na banda mais grave em até 13 dB. O medidor faz o mesmo, porque as notas devem concordar.
- **Os últimos 10 ms de cada quadro não têm efeito no peso para um início rápido.** O Desvio75 também faz isso. Não se sabe se o programa dos autores faz o mesmo.
- **Depois de uma mudança do loudness,** as notas não são corretas por até 10 s.
- A comparação com o programa dos autores usou somente um sinal de teste. O nosso medidor não teve comparação com ouvintes.

Use os valores para comparar estações ou ajustes diferentes de um processador.

## Exatidão

Para o sinal de teste, os três valores concordam com os do Perceptual Punch Tool em até 0,02. Um teste contém esses valores.

Uma comparação com o Desvio75 usou 55 s de bateria, baixo, tons e ruído calculados:

| Taxa de amostragem | Maior diferença do `p95` |
|---|---|
| 48 kHz | menos de 0,0001 dB |
| 44,1 kHz | 0,004 dB |
| 32 kHz | 0,022 dB |
| 75 kHz e 96 kHz, sem áudio acima de 24 kHz | normalmente 0,03 dB ou menos, e até 0,5 dB por um momento depois de uma mudança do nível |

Acima de 48 kHz, o overseer remove do loudness o áudio acima de 24 kHz, como a BS.1770-6 especifica. O Desvio75 não fazia isso. Com ruído forte acima de 24 kHz, a diferença usual foi de 0,2 dB a 0,6 dB. Perto de uma mudança do programa, ela foi de até 14 dB por um momento.

O `restart` remove todas as amostras e valores guardados. O Desvio75 continuava depois de uma lacuna como se ela não existisse.

Em um Intel Xeon, o medidor precisa de aproximadamente 10 ms a 15 ms para 1 s de áudio. Não há medição em um Raspberry Pi.
