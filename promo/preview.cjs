function jpeg(c){for(let q=94;q>20;q-=6){let b=c.toBuffer('image/jpeg',q);if(b.length<900000)return b}throw Error('Preview size limit')}
module.exports=jpeg;